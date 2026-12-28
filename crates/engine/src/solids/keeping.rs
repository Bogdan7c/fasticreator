//! Запись посчитанного мира на диск. Идёт в потоке расчёта: только он умеет вернуть в видеопамять выброшенный кусок. Сам файл
//! пишет другой поток, чтобы диск расчёту не мешал.
use super::{
    kept::{KeepReport, TapeOrder, TapeWriter},
    track::{Course, REEL_STEPS},
};
use media_engine::Gpu;
use physics::ReelShape;
use std::{path::PathBuf, sync::Arc};

/// Просьба записать посчитанный мир на диск.
pub(super) struct Keeping {
    course: Arc<Course>,
    /// Пока файл пишут, мир нужен, даже если его никто не показывает.
    _ticket: Arc<()>,
    path: PathBuf,
    report: Arc<KeepReport>,
    /// `None` — ещё не начали.
    writer: Option<TapeWriter>,
    /// Сколько кусков отдано на запись.
    sent: usize,
    shape: Option<ReelShape>,
}

impl Keeping {
    pub(super) fn new(course: Arc<Course>, path: PathBuf) -> Self {
        Self {
            _ticket: course.ticket(),
            course,
            path,
            report: Arc::default(),
            writer: None,
            sent: 0,
            shape: None,
        }
    }

    pub(super) const fn report(&self) -> &Arc<KeepReport> {
        &self.report
    }

    /// Отдаёт на запись следующий кусок. `true` — здесь больше делать нечего. `bring` возвращает в видеопамять куски мира,
    /// которых ждут.
    pub(super) fn advance(&mut self, gpu: &Gpu, bring: impl FnOnce(&Arc<Course>)) -> bool {
        match self.next(gpu, bring) {
            Ok(is_done) => is_done,
            Err(reason) => {
                self.report.finish(Err(reason));
                true
            }
        }
    }

    fn next(&mut self, gpu: &Gpu, bring: impl FnOnce(&Arc<Course>)) -> Result<bool, String> {
        let progress = self.course.progress();
        if !progress.is_over() {
            // Писать начинают с готового: описание шагов стоит в файле одним куском.
            return Ok(false);
        }
        let Some(layout) = progress.layout().cloned() else {
            return Err("there is nothing to calculate here".to_owned());
        };
        if progress.is_broken() {
            return Err("the calculation has failed".to_owned());
        }
        let steps = progress.steps().to_vec();
        let reel = progress.reel(self.sent);
        drop(progress);
        let reels = steps.len().div_ceil(REEL_STEPS);
        if reels == 0 {
            return Err("there is nothing to calculate here".to_owned());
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
            self.course.progress().reel(self.sent)
        });
        let Some(reel) = reel else {
            // Тела этого мира ещё собирают.
            return Ok(false);
        };
        let shape = *self.shape.get_or_insert_with(|| layout.shape);
        if self.writer.is_none() {
            self.report.expect(reels);
            let order = TapeOrder {
                layout: layout.print,
                first: layout.first,
                shape,
                steps: steps.clone(),
                ..TapeOrder::about(&self.course.world, self.path.clone())
            };
            let course = self.course.clone();
            let keep = move |tape| course.keep(Arc::new(tape));
            let writer = TapeWriter::start(order, self.report.clone(), keep);
            self.writer = Some(writer.map_err(|error| error.to_string())?);
        }
        let left = steps.len() - self.sent * REEL_STEPS;
        let own = ReelShape {
            steps: left.min(REEL_STEPS),
            ..shape
        };
        let bytes = reel.download(gpu, own).map_err(|error| error.to_string())?;
        self.sent += 1;
        let is_taken = self.writer.as_ref().is_some_and(|writer| writer.add(bytes));
        // Писатель остановился сам, и причина уже в отчёте.
        Ok(!is_taken)
    }
}
