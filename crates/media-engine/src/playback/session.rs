//! Состояние проигрывания без потоков и устройств: что показывать и что готовить дальше.
use super::{
    clock::{AudioClock, Clock},
    meter_tape::MeterTape,
    pace::PaceLog,
    programme::{PlannedProgramme, SideView, ViewPace},
    ready_frames::{FramePurpose, Motion, PictureSources, SourcesChange, Stills},
    skips::{LastFrame, Mark, Room, Stride},
    stumble::{Shown, StumbleWatch},
};
use crate::{
    audio::SoundLevels,
    journal::{self, Skip, WhySkipped},
    render::{Detail, LayerIssue, RenderedFrame},
    snaps::{SnapOrder, SoundTape},
    stacks::StackShelf,
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use trace::{FrameTrace, JobId, PlanId, PlanTrace};

/// Сколько кадров готовить заранее: переживают короткую заминку, но не копят задержку.
const LOOKAHEAD_FRAMES: usize = 3;
/// На сколько вперёд открывать файлы следующих клипов: пара потоков 8K доматывается до нужного кадра
/// больше секунды.
const PREPARE_AHEAD: MediaTime = MediaTime::from_ticks(2 * crate::time::TICKS_PER_SECOND);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackPhase {
    Paused,
    /// Воспроизведение запрошено, но первый кадр или звук ещё не готов.
    Buffering,
    Playing,
    /// Доиграли до конца монтажа.
    Ended,
}

/// Что рисовать следующим.
#[derive(Clone, Debug)]
pub(super) struct PictureJob {
    pub(super) timeline: Arc<Timeline>,
    /// Другие виды этого же кадра.
    pub(super) views: Vec<SideView>,
    /// Откуда брать готовые кадры.
    pub(super) stacks: Option<StackShelf>,
    /// Можно ли облегчить картинку.
    pub(super) detail: Detail,
    pub(super) at: MediaTime,
    pub(super) output: PixelSize,
    /// Номера кадра: едут с ним до самого показа.
    pub(super) trace: FrameTrace,
    pub(super) purpose: FramePurpose,
    /// Сколько кадров уже ждали показа, когда заказали этот.
    pub(super) ready_frames: usize,
    /// Что в этом кадре снять.
    pub(super) snaps: Option<Arc<SnapOrder>>,
    /// Когда его заказали.
    ordered: Mark,
    document: u64,
    content: u64,
    start: u64,
    /// Номер кадра в проигрывании; пусто для кадра на паузе.
    index: Option<i64>,
}

/// Кадр, над которым процессор закончил работу.
pub(super) struct Drawn {
    pub(super) picture: RenderedFrame,
    pub(super) finished: Instant,
}

impl PictureJob {
    /// Кадр для проигрывания, а не для паузы.
    pub(super) const fn is_playing(&self) -> bool {
        self.index.is_some()
    }

    /// Пуск, к часам которого привязан кадр. У кадра паузы его нет.
    pub(super) fn played_in(&self) -> Option<u64> {
        self.index.map(|_| self.start)
    }
}

/// Кадр, ждущий окна, и когда за него взялись.
struct Waiting {
    drawn: Drawn,
    ordered: Instant,
}

pub(super) enum PictureWork {
    Render(PictureJob),
    /// Кадры готовы, есть время открыть файлы будущих клипов.
    Prepare(Arc<Timeline>, MediaTime, Option<StackShelf>, Detail),
    /// Кадр на паузе показан облегчённым. Если за это время ничего не случится, он уточнится.
    RefineIn(Duration),
    Wait,
}

pub(super) struct Session {
    pub(super) timeline: Arc<Timeline>,
    /// Откуда взялся нынешний монтаж.
    plan: PlanTrace,
    views: Vec<SideView>,
    sources: PictureSources,
    /// С какого времени на экране облегчённый кадр.
    rough_since: Option<Instant>,
    pub(super) pace: PaceLog,
    output: PixelSize,
    phase: PlaybackPhase,
    /// Позиция, пока часы стоят.
    position: MediaTime,
    rate: f64,
    clock: Option<Clock>,
    /// Меняется, когда открыли другой проект: его кадры чужие и показывать их нельзя.
    document: u64,
    /// Меняется вместе с монтажом или размером: готовые кадры устаревают.
    content: u64,
    /// Меняется с каждым запуском: звук по нему узнаёт, откуда играть.
    start: u64,
    ready: VecDeque<Waiting>,
    /// Не стояла ли картинка дольше положенного между кадрами, которые забирало окно.
    stumbles: StumbleWatch,
    /// Кадр, готовившийся последним.
    last: Option<LastFrame>,
    /// Когда окно в последний раз приходило за кадром.
    visited: Option<Instant>,
    /// Что показано последним: содержимое и момент.
    shown: Option<(u64, MediaTime)>,
    fresh: Option<RenderedFrame>,
    sound: SoundReadiness,
    meters: MeterTape,
    pub(super) sound_issues: Vec<LayerIssue>,
    pub(super) device_error: Option<String>,
    pub(super) shutdown: bool,
}

pub(super) enum SoundReadiness {
    Pending,
    /// Буфер карты полон, время ведёт она.
    Device(Arc<AudioClock>),
    /// Карты нет или скорость слишком велика: идём по системным часам.
    Silent,
}

impl Session {
    pub(super) fn new(timeline: Arc<Timeline>, output: PixelSize) -> Self {
        let plan = PlanTrace::fresh();
        journal::planned(&plan);
        Self {
            timeline,
            plan,
            views: Vec::new(),
            sources: PictureSources::default(),
            rough_since: None,
            pace: PaceLog::default(),
            output,
            phase: PlaybackPhase::Paused,
            position: MediaTime::ZERO,
            rate: 1.0,
            clock: None,
            document: 0,
            content: 0,
            start: 0,
            ready: VecDeque::new(),
            stumbles: StumbleWatch::default(),
            last: None,
            visited: None,
            shown: None,
            fresh: None,
            sound: SoundReadiness::Pending,
            meters: MeterTape::default(),
            sound_issues: Vec::new(),
            device_error: None,
            shutdown: false,
        }
    }

    pub(super) fn phase(&self) -> PlaybackPhase {
        self.phase
    }

    #[cfg(test)]
    pub(super) fn still_position(&self) -> MediaTime {
        self.position
    }

    pub(super) fn rate(&self) -> f64 {
        self.rate
    }

    pub(super) fn start_number(&self) -> u64 {
        self.start
    }

    /// Номер плана, по которому показывают нынешний монтаж.
    pub(super) fn plan_number(&self) -> PlanId {
        self.plan.plan
    }

    pub(super) fn content_number(&self) -> u64 {
        self.content
    }

    pub(super) fn position(&self, now: Instant) -> MediaTime {
        let at = self
            .clock
            .as_ref()
            .map_or(self.position, |clock| clock.position(now));
        at.clamp(MediaTime::ZERO, self.timeline.duration.max(MediaTime::ZERO))
    }

    /// Новый монтаж или размер. Проигрывание не прерывается: звук и кадры
    /// продолжаются с текущего места уже по новой версии.
    pub(super) fn replace_content(
        &mut self,
        programme: impl Into<PlannedProgramme>,
        output: PixelSize,
    ) {
        let PlannedProgramme { programme, trace } = programme.into();
        journal::planned(&trace);
        self.plan = trace;
        self.timeline = programme.timeline;
        self.views = programme.views;
        self.output = output;
        self.content += 1;
        self.sound_issues.clear();
        self.drop_ready();
        self.position = self.position.min(self.timeline.duration);
        if self.phase == PlaybackPhase::Ended {
            self.phase = PlaybackPhase::Paused;
        }
    }

    /// Куда складывать звук, который уходит к карте.
    pub(super) fn sound_tape(&self) -> Option<Arc<SoundTape>> {
        self.sources.snaps.as_ref()?.sound.clone()
    }

    /// Дальше картинку берут отсюда. Отвечает, соберут ли заново уже нарисованное.
    pub(super) fn draw_from(&mut self, sources: PictureSources) -> SourcesChange {
        let motion = match self.phase {
            PlaybackPhase::Playing | PlaybackPhase::Buffering => Motion::Plays,
            PlaybackPhase::Paused | PlaybackPhase::Ended => Motion::Stands,
        };
        let change = self.sources.change_to(&sources, motion);
        self.sources = sources;
        if change == SourcesChange::Redraws {
            self.redraw();
        }
        change
    }

    /// Тот же монтаж, но рисуется теперь иначе: готовые кадры надо собрать заново.
    pub(super) fn redraw(&mut self) {
        self.content += 1;
        self.drop_ready();
    }

    /// Другой проект: начинаем с нуля и забываем всё, что нарисовано для прежнего.
    pub(super) fn open(&mut self, programme: impl Into<PlannedProgramme>, output: PixelSize) {
        self.document += 1;
        self.phase = PlaybackPhase::Paused;
        self.clock = None;
        self.position = MediaTime::ZERO;
        self.shown = None;
        self.show_next(None);
        self.replace_content(programme, output);
    }

    pub(super) fn play(&mut self, rate: f64, now: Instant) {
        self.position = self.position(now);
        let at_the_edge = if rate > 0.0 {
            self.position >= self.timeline.duration
        } else {
            self.position <= MediaTime::ZERO
        };
        if at_the_edge || rate == 0.0 {
            return;
        }
        self.rate = rate;
        self.restart();
    }

    /// Останавливает на границе кадра, который виден сейчас.
    pub(super) fn pause(&mut self, now: Instant) {
        if self.clock.is_some() {
            let frame_rate = self.timeline.frame_rate;
            self.position = frame_rate.frame_start(frame_rate.frame_index(self.position(now)));
        }
        if self.phase != PlaybackPhase::Ended {
            self.phase = PlaybackPhase::Paused;
        }
        self.clock = None;
        self.drop_ready();
    }

    pub(super) fn seek(&mut self, at: MediaTime) {
        self.position = at.clamp(MediaTime::ZERO, self.timeline.duration.max(MediaTime::ZERO));
        match self.phase {
            PlaybackPhase::Playing | PlaybackPhase::Buffering => self.restart(),
            PlaybackPhase::Paused | PlaybackPhase::Ended => {
                self.phase = PlaybackPhase::Paused;
                self.drop_ready();
            }
        }
    }

    fn restart(&mut self) {
        self.phase = PlaybackPhase::Buffering;
        self.clock = None;
        self.start += 1;
        self.sound = SoundReadiness::Pending;
        self.meters.clear();
        self.drop_ready();
        // Прыжок человека и смена скорости — не заминка: счёт начинается заново.
        self.stumbles.forget();
    }

    /// Громкость куска, который начнёт звучать через `starts_at` после запуска `start`.
    pub(super) fn record_levels(&mut self, start: u64, starts_at: Duration, levels: SoundLevels) {
        if start == self.start {
            self.meters.record(starts_at, levels);
        }
    }

    /// Громкость того, что слышно сейчас; пока игра не идёт — тишина.
    pub(super) fn levels(&mut self, now: Instant) -> SoundLevels {
        match (&self.clock, self.phase) {
            (Some(clock), PlaybackPhase::Playing) => self.meters.heard_by(clock.played(now)),
            _ => SoundLevels::default(),
        }
    }

    fn drop_ready(&mut self) {
        for waiting in self.ready.drain(..) {
            journal::unused(waiting.drawn.picture.trace);
        }
        self.last = None;
    }

    /// Кладёт окну кадр вместо прежнего. За прежним оно так и не пришло.
    fn show_next(&mut self, frame: Option<RenderedFrame>) {
        if let Some(left) = std::mem::replace(&mut self.fresh, frame) {
            journal::unused(left.trace);
        }
    }

    /// Проигрыватель закрывают: ни один готовый кадр уже не понадобится.
    pub(super) fn close(&mut self) {
        self.shutdown = true;
        self.drop_ready();
        self.show_next(None);
    }

    /// Звук готов (или его не будет) для запуска номер `start`.
    pub(super) fn sound_ready(&mut self, start: u64, sound: SoundReadiness, now: Instant) {
        if start == self.start {
            self.sound = sound;
            self.start_clock_if_ready(now);
        }
    }

    /// Звук сломался посреди игры: дальше идём по системным часам с того же места.
    pub(super) fn continue_silently(&mut self, start: u64, now: Instant) {
        if start != self.start {
            return;
        }
        self.sound = SoundReadiness::Silent;
        self.meters.clear();
        if self.phase == PlaybackPhase::Playing {
            self.clock = Some(Clock::System {
                from: self.position(now),
                started: now,
                rate: self.rate,
            });
        } else {
            self.start_clock_if_ready(now);
        }
    }

    /// Часы пускаем, только когда готовы и звук, и первый кадр.
    fn start_clock_if_ready(&mut self, now: Instant) {
        let nothing_to_draw = self.next_index(self.position).is_none();
        if self.phase != PlaybackPhase::Buffering || (self.ready.is_empty() && !nothing_to_draw) {
            return;
        }
        let from = self.position;
        self.clock = Some(match &self.sound {
            SoundReadiness::Pending => return,
            SoundReadiness::Device(clock) => Clock::Sound {
                from,
                clock: clock.clone(),
                rate: self.rate,
            },
            SoundReadiness::Silent => Clock::System {
                from,
                started: now,
                rate: self.rate,
            },
        });
        self.phase = PlaybackPhase::Playing;
    }

    /// Слышно ли показ: он идёт, в монтаже есть чему звучать, и карта это играет. На краю монтажа его остановят потоки самого проигрывателя.
    pub(super) fn is_heard(&self) -> bool {
        let is_going = matches!(
            self.phase,
            PlaybackPhase::Playing | PlaybackPhase::Buffering
        );
        is_going && self.timeline.has_sound() && !matches!(self.sound, SoundReadiness::Silent)
    }

    /// Останавливает часы на краю монтажа.
    pub(super) fn settle(&mut self, now: Instant) {
        if self.phase != PlaybackPhase::Playing {
            return;
        }
        let at = self.position(now);
        if self.rate > 0.0 && at >= self.timeline.duration {
            self.position = self.timeline.duration;
            self.phase = PlaybackPhase::Ended;
        } else if self.rate < 0.0 && at <= MediaTime::ZERO {
            self.position = MediaTime::ZERO;
            self.phase = PlaybackPhase::Paused;
        } else {
            return;
        }
        self.clock = None;
        self.drop_ready();
    }

    /// На двойной скорости готовится каждый второй кадр.
    fn step(&self) -> i64 {
        (self.rate.abs().round() as i64).max(1)
    }

    /// Номер кадра, который пора готовить, или `None` за краем монтажа.
    fn next_index(&self, at: MediaTime) -> Option<i64> {
        let frame_rate = self.timeline.frame_rate;
        let now = frame_rate.frame_index(at);
        let step = self.step();
        let last = self.last.map(|last| last.index);
        let index = match (last, self.rate > 0.0) {
            (None, _) => now,
            // Отстали — пропускаем кадры, которые всё равно уже поздно показывать.
            (Some(last), true) => (last + step).max(now),
            (Some(last), false) => (last - step).min(now),
        };
        (index >= 0 && frame_rate.frame_start(index) < self.timeline.duration).then_some(index)
    }

    pub(super) fn picture_work(&self, now: Instant) -> PictureWork {
        let job = |at, index: Option<i64>, purpose| {
            let trace = FrameTrace::ordered(Some(self.plan.plan));
            PictureWork::Render(PictureJob {
                timeline: self.timeline.clone(),
                views: self.views_for(index),
                stacks: self.sources.frames.shelf_for(purpose).cloned(),
                detail: self.sources.detail_for(purpose),
                at,
                output: self.output,
                trace,
                purpose,
                ready_frames: self.ready.len(),
                snaps: self.sources.snaps_for(purpose, trace),
                ordered: self.mark(now),
                document: self.document,
                content: self.content,
                start: self.start,
                index,
            })
        };
        match self.phase {
            PlaybackPhase::Paused | PlaybackPhase::Ended => {
                let at = self.still_moment();
                if self.shown != Some((self.content, at)) {
                    return job(at, None, FramePurpose::Still);
                }
                let (Some(since), Stills::ExactAfter(patience)) =
                    (self.rough_since, self.sources.stills)
                else {
                    return PictureWork::Wait;
                };
                match patience.checked_sub(now.saturating_duration_since(since)) {
                    Some(left) if !left.is_zero() => PictureWork::RefineIn(left),
                    _ => job(at, None, FramePurpose::ExactStill),
                }
            }
            PlaybackPhase::Buffering | PlaybackPhase::Playing => {
                let at = self.position(now);
                if self.has_room() {
                    match self.next_index(at) {
                        Some(index) => job(
                            self.timeline.frame_rate.frame_start(index),
                            Some(index),
                            FramePurpose::Playing,
                        ),
                        None => PictureWork::Wait,
                    }
                } else {
                    PictureWork::Prepare(
                        self.timeline.clone(),
                        at.saturating_add(PREPARE_AHEAD),
                        self.sources
                            .frames
                            .shelf_for(FramePurpose::Playing)
                            .cloned(),
                        self.sources.detail_for(FramePurpose::Playing),
                    )
                }
            }
        }
    }

    /// Виды для кадра проигрывания `index` или, если его нет, для кадра на паузе.
    fn views_for(&self, index: Option<i64>) -> Vec<SideView> {
        let is_still = index.is_none();
        let views = self.views.iter();
        views
            .filter(|view| is_still || view.pace == ViewPace::EveryFrame)
            .cloned()
            .collect()
    }

    /// Кадр для паузы. В самом конце монтажа показываем последний кадр, а не пустоту.
    fn still_moment(&self) -> MediaTime {
        let frame_rate = self.timeline.frame_rate;
        if self.position < self.timeline.duration || self.timeline.duration <= MediaTime::ZERO {
            return self.position;
        }
        let one_tick = MediaTime::from_ticks(1);
        frame_rate
            .frame_start(frame_rate.frame_index(self.timeline.duration.saturating_sub(one_tick)))
    }

    pub(super) fn picture_done(&mut self, job: &PictureJob, drawn: Drawn, now: Instant) {
        if job.document != self.document || self.shutdown {
            journal::unused(job.trace);
            return;
        }
        match job.index {
            None => {
                // При быстрой перемотке показываем и слегка устаревший кадр: лучше он,
                // чем застывшая картинка. Актуальный будет нарисован следом.
                if matches!(self.phase, PlaybackPhase::Paused | PlaybackPhase::Ended) {
                    self.rough_since = drawn.picture.is_rough.then_some(now);
                    self.shown = Some((job.content, job.at));
                    self.show_next(Some(drawn.picture));
                } else {
                    journal::unused(job.trace);
                }
            }
            Some(index) => {
                let actual = job.content == self.content && job.start == self.start;
                if actual
                    && matches!(
                        self.phase,
                        PlaybackPhase::Buffering | PlaybackPhase::Playing
                    )
                {
                    self.tell_skips(job, index);
                    self.last = Some(LastFrame {
                        index,
                        frame: job.trace.frame,
                        work: job.trace.work,
                        ordered: job.ordered,
                        drawn: self.mark(drawn.finished),
                        room: None,
                    });
                    let ordered = job.ordered.at;
                    self.ready.push_back(Waiting { drawn, ordered });
                    self.start_clock_if_ready(now);
                } else {
                    journal::unused(job.trace);
                }
            }
        }
    }

    /// Считает кадры, пропавшие перед кадром `index`, и рассказывает, из-за чего.
    fn tell_skips(&mut self, job: &PictureJob, index: i64) {
        let Some(last) = self.last else { return };
        let missed = self
            .pace
            .drawn(Some(last.index), index, self.step(), job.at);
        for skip in last.skips_before(job.ordered, missed, self.stride()) {
            journal::skipped(job.trace, job.at, skip);
        }
    }

    fn stride(&self) -> Stride {
        let step = self.step();
        Stride {
            by: if self.rate < 0.0 { -step } else { step },
            lasts: self.frame_length(),
        }
    }

    fn mark(&self, at: Instant) -> Mark {
        let frame_rate = self.timeline.frame_rate;
        let place = self.position(at);
        let visible = frame_rate.frame_index(place);
        // Назад кадр показывают, дойдя до его начала, а не с его конца.
        let is_due = self.rate > 0.0 || frame_rate.frame_start(visible) == place;
        Mark {
            at,
            due: if is_due { visible } else { visible + 1 },
        }
    }

    /// Записывает, что окно не приходило, хотя готовый кадр уже пора было показать. Меньше времени одного кадра —
    /// обычный ход: окно и монтаж тикают вразнобой.
    fn window_away(&self, now: Instant) -> Option<JobId> {
        let first = &self.ready.front()?.drawn;
        let due = self.clock.as_ref()?.reaches(first.picture.at)?;
        let since = due.max(first.finished);
        let since = self.visited.map_or(since, |visited| since.max(visited));
        if now.saturating_duration_since(since) < self.frame_length() {
            return None;
        }
        journal::window_away(since, now)
    }

    /// Кадр, который пора показать, если он сменился.
    pub(super) fn take_picture(&mut self, now: Instant) -> Option<RenderedFrame> {
        let window_away = if self.phase == PlaybackPhase::Playing {
            self.window_away(now)
        } else {
            None
        };
        self.visited = Some(now);
        // Когда взялись за кадр, доставшийся окну в этот раз, и когда его дорисовали.
        let mut taken = None;
        if self.phase == PlaybackPhase::Playing {
            self.stumbles.visit(now);
            let at = self.position(now);
            let due = |drawn: &Drawn| {
                if self.rate > 0.0 {
                    drawn.picture.at <= at
                } else {
                    drawn.picture.at >= at
                }
            };
            let was_full = !self.has_room();
            while self
                .ready
                .front()
                .is_some_and(|waiting| due(&waiting.drawn))
            {
                let next = self.ready.pop_front().map(|waiting| {
                    taken = Some((waiting.ordered, waiting.drawn.finished));
                    waiting.drawn.picture
                });
                let missed = std::mem::replace(&mut self.fresh, next);
                if let Some(missed) = missed {
                    let why = WhySkipped::TakenLate(window_away);
                    journal::skipped(missed.trace, missed.at, Skip { frames: 1, why });
                }
                self.shown = self.fresh.as_ref().map(|frame| (self.content, frame.at));
                // Если пауза застанет именно его, новый кадр просить не станут: уточнят этот.
                let is_rough = self.fresh.as_ref().is_some_and(|frame| frame.is_rough);
                self.rough_since = is_rough.then_some(now);
            }
            if was_full && self.has_room() {
                let since = self.mark(now);
                let room = Room { since, window_away };
                self.last = self.last.map(|last| LastFrame {
                    room: Some(room),
                    ..last
                });
            }
        }
        let frame = self.fresh.take()?;
        let behind = self.behind(&frame, now);
        journal::handed(frame.trace, behind, window_away);
        // Отставание меньше одного кадра глазом не отличить.
        if let Some(by) = behind.filter(|behind| *behind >= self.frame_length()) {
            journal::drifted(frame.trace, by, window_away);
        }
        if let Some((ordered, finished)) = taken {
            let is_window_away = window_away.is_some();
            let lasts = self.frame_length();
            // Пока звук не дошёл до динамика, часы стоят и картинка ждёт их по праву.
            let clock = self.clock.as_ref();
            let Some(clock) = clock.filter(|clock| !clock.played(now).is_zero()) else {
                self.stumbles.forget();
                return Some(frame);
            };
            let shown = Shown {
                now,
                ordered,
                finished,
                is_window_away,
                sound_jumps: clock.jumps(),
                lasts,
            };
            if let Some(stumble) = self.stumbles.shown(&shown) {
                journal::stumbled(frame.trace, stumble, window_away);
            }
        }
        Some(frame)
    }

    /// Можно ли рисовать впрок ещё.
    fn has_room(&self) -> bool {
        self.ready.len() < LOOKAHEAD_FRAMES
    }

    /// На сколько позже своего мгновения кадр попал к окну. `None` — у кадра паузы такого мгновения нет.
    fn behind(&self, frame: &RenderedFrame, now: Instant) -> Option<Duration> {
        let clock = self.clock.as_ref()?;
        Some(now.saturating_duration_since(clock.reaches(frame.at)?))
    }

    /// Сколько один кадр остаётся на экране на нынешней скорости.
    fn frame_length(&self) -> Duration {
        let montage = self.timeline.frame_rate.frame_start(self.step());
        Duration::try_from_secs_f64(montage.as_secs_f64() / self.rate.abs()).unwrap_or_default()
    }

    /// Когда должен быть виден кадр `at` пуска `start`. `None` — играет уже другой пуск или часы стоят.
    pub(super) fn due(&self, start: u64, at: MediaTime) -> Option<Instant> {
        let is_current = start == self.start && self.phase == PlaybackPhase::Playing;
        let clock = self.clock.as_ref().filter(|_| is_current)?;
        clock.reaches(at)
    }
}
