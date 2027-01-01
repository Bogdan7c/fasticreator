//! Запись посчитанного мира на диск. Идёт в потоке расчёта: только он умеет вернуть в видеопамять выброшенный кусок. Сам файл
//! пишет другой поток, чтобы диск расчёту не мешал.
use super::{
    head::Key,
    kept::{QUEUED, TapeOrder, TapeWriter},
    recording::{KeepFailure, Told},
    track::{Course, REEL_STEPS},
};
use media_engine::{Gpu, playback::Wake};
use physics::ReelShape;
use std::{path::PathBuf, sync::Arc};

/// О чём просят поток расчёта.
pub(super) enum Goal {
    /// Собрать тела: без них не узнать ни имени файла, ни того, годится ли лежащий.
    Bodies,
    /// Досчитать и записать ленту в этот черновик. `document` — отпечаток того же падения по одному документу.
    File { draft: PathBuf, document: Key },
}

/// Просьба записать посчитанный мир на диск.
pub(super) struct Keeping {
    course: Arc<Course>,
    /// Пока файл пишут, мир нужен, даже если его никто не показывает. `None` — велели подождать, и считать его ради файла незачем.
    ticket: Option<Arc<()>>,
    goal: Goal,
    told: Arc<Told>,
    /// Будит поток расчёта, когда писатель освободился.
    wakes_works: Wake,
    /// `None` — ещё не начали.
    writer: Option<TapeWriter>,
    /// Сколько кусков отдано на запись.
    sent: usize,
    shape: Option<ReelShape>,
    /// Который расчёт мира пишут.
    round: u64,
}

impl Keeping {
    pub(super) fn new(course: Arc<Course>, goal: Goal, told: Arc<Told>, wakes_works: Wake) -> Self {
        Self {
            ticket: None,
            course,
            goal,
            told,
            wakes_works,
            writer: None,
            sent: 0,
            shape: None,
            round: 0,
        }
    }

    pub(super) const fn course(&self) -> &Arc<Course> {
        &self.course
    }

    /// Мир посчитали заново: от прежнего расчёта в файле не останется ничего.
    fn start_again(&mut self, round: u64) {
        if let Some(writer) = self.writer.take() {
            writer.abandon();
        }
        self.told.starts_again();
        self.sent = 0;
        self.shape = None;
        self.round = round;
    }

    /// Больше эту запись никто не продолжит.
    pub(super) fn end(&self, why: KeepFailure) {
        self.told.finish(Err(why));
    }

    /// Поток расчёта сделал ещё шаг, пусть и для другого мира: очередь движется.
    pub(super) fn tell(&self) {
        self.told.tell();
    }

    /// Велели подождать — мир больше не держат: считать его станут, только если на него смотрит кто-то ещё.
    pub(super) fn heed(&mut self) {
        if self.told.is_held() {
            self.ticket = None;
        } else if self.ticket.is_none() {
            self.ticket = Some(self.course.ticket());
        }
    }

    /// Есть ли чем заняться прямо сейчас. Иначе поток может спать: его разбудит расчёт, писатель или тот, кто о записи попросил.
    pub(super) fn has_work(&self) -> bool {
        // Расчёт ждать писателя не должен: полна очередь — кусок отдадут потом.
        let has_room = || self.sent.saturating_sub(self.told.written()) < QUEUED;
        // Писать начинают с готового: описание шагов стоит в файле одним куском.
        let is_ready = || {
            let progress = self.course.progress();
            let is_enough = matches!(self.goal, Goal::Bodies) && progress.layout().is_some();
            is_enough || progress.is_over()
        };
        self.told.is_left() || !self.told.is_held() && has_room() && is_ready()
    }

    /// Отдаёт на запись следующий кусок. `true` — здесь больше делать нечего. `bring` возвращает в видеопамять куски мира,
    /// которых ждут.
    pub(super) fn advance(&mut self, gpu: &Gpu, bring: impl FnOnce(&Arc<Course>)) -> bool {
        if self.told.is_left() {
            self.end(KeepFailure::Stopped);
            return true;
        }
        if !self.has_work() {
            return false;
        }
        match self.next(gpu, bring) {
            Ok(is_done) => is_done,
            Err(why) => {
                self.end(why);
                true
            }
        }
    }

    fn next(&mut self, gpu: &Gpu, bring: impl FnOnce(&Arc<Course>)) -> Result<bool, KeepFailure> {
        let progress = self.course.progress();
        if progress.is_broken() {
            // Ролик с такой физикой не пишут, и файл с нею врал бы так же.
            return Err(KeepFailure::Broken);
        }
        let round = progress.round();
        if round != self.round {
            drop(progress);
            self.start_again(round);
            return Ok(false);
        }
        let layout = progress.layout().cloned().ok_or(KeepFailure::Nothing)?;
        let Goal::File { draft, document } = &self.goal else {
            drop(progress);
            self.told.finish(Ok(()));
            return Ok(true);
        };
        let steps = progress.steps().to_vec();
        let reel = progress.reel(self.sent);
        drop(progress);
        let reels = steps.len().div_ceil(REEL_STEPS);
        if reels == 0 {
            return Err(KeepFailure::Nothing);
        }
        if self.sent == reels {
            // Очередь закрывается, и писатель дописывает конец файла сам.
            self.writer = None;
            return Ok(true);
        }
        // Вернувшийся кусок забирают сразу: уборка сочла бы его лишним, и он возвращался бы без конца.
        let reel = reel.or_else(|| {
            self.course.want_reel(self.sent);
            bring(&self.course);
            let progress = self.course.progress();
            // Возвращали один кусок, а заново посчитали весь мир.
            let is_same = progress.round() == round;
            is_same.then(|| progress.reel(self.sent)).flatten()
        });
        let Some(reel) = reel else {
            // Тела этого мира ещё собирают, или считают его заново.
            return Ok(false);
        };
        let shape = *self.shape.get_or_insert_with(|| layout.shape);
        if self.writer.is_none() {
            self.told.expect(reels);
            let world = &self.course.world;
            let order = TapeOrder::new(world, (&layout, steps.clone()), *document, draft.clone());
            let writer = TapeWriter::start(order, &self.told, &self.wakes_works)?;
            self.writer = Some(writer);
        }
        let left = steps.len() - self.sent * REEL_STEPS;
        let own = ReelShape {
            steps: left.min(REEL_STEPS),
            ..shape
        };
        let bytes = reel.download(gpu, own)?;
        self.sent += 1;
        let is_taken = self.writer.as_ref().is_some_and(|writer| writer.add(bytes));
        // Писатель остановился сам, и причину он уже назвал.
        Ok(!is_taken)
    }
}
