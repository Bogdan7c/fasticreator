//! Состояние проигрывания без потоков и устройств: что показывать и что готовить дальше.
use super::{
    clock::{AudioClock, Clock},
    meter_tape::MeterTape,
    pace::PaceLog,
    programme::{PlannedProgramme, SideView, ViewPace},
    ready_frames::{FramePurpose, PictureSources, Stills},
};
use crate::{
    audio::SoundLevels,
    journal,
    render::{Detail, LayerIssue, RenderedFrame},
    stacks::StackShelf,
    time::MediaTime,
    timeline::{PixelSize, Timeline},
};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use trace::{FrameId, FrameTrace, PlanTrace};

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
    document: u64,
    content: u64,
    start: u64,
    /// Номер кадра в проигрывании; пусто для кадра на паузе.
    index: Option<i64>,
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
    ready: VecDeque<RenderedFrame>,
    /// Номер кадра, готовившегося последним.
    last_index: Option<i64>,
    last_frame: Option<FrameId>,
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
            last_index: None,
            last_frame: None,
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

    pub(super) fn draw_from(&mut self, sources: PictureSources) {
        self.sources = sources;
        self.redraw();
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
        self.fresh = None;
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
        for frame in self.ready.drain(..) {
            journal::unused(frame.trace);
        }
        self.last_index = None;
        self.last_frame = None;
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
        let index = match (self.last_index, self.rate > 0.0) {
            (None, _) => now,
            // Отстали — пропускаем кадры, которые всё равно уже поздно показывать.
            (Some(last), true) => (last + step).max(now),
            (Some(last), false) => (last - step).min(now),
        };
        (index >= 0 && frame_rate.frame_start(index) < self.timeline.duration).then_some(index)
    }

    pub(super) fn picture_work(&self, now: Instant) -> PictureWork {
        let job = |at, index: Option<i64>, purpose| {
            PictureWork::Render(PictureJob {
                timeline: self.timeline.clone(),
                views: self.views_for(index),
                stacks: self.sources.frames.shelf_for(purpose).cloned(),
                detail: self.sources.detail_for(purpose),
                at,
                output: self.output,
                trace: FrameTrace::ordered(Some(self.plan.plan)),
                purpose,
                ready_frames: self.ready.len(),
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
                if self.ready.len() < LOOKAHEAD_FRAMES {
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

    pub(super) fn picture_done(&mut self, job: &PictureJob, frame: RenderedFrame, now: Instant) {
        if job.document != self.document {
            journal::unused(job.trace);
            return;
        }
        match job.index {
            None => {
                // При быстрой перемотке показываем и слегка устаревший кадр: лучше он,
                // чем застывшая картинка. Актуальный будет нарисован следом.
                if matches!(self.phase, PlaybackPhase::Paused | PlaybackPhase::Ended) {
                    self.rough_since = frame.is_rough.then_some(now);
                    self.shown = Some((job.content, job.at));
                    self.fresh = Some(frame);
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
                    let step = self.step();
                    let missed = self.pace.drawn(self.last_index, index, step, job.at);
                    journal::skipped(job.trace, self.last_frame, missed, job.at);
                    self.last_index = Some(index);
                    self.last_frame = job.trace.frame;
                    self.ready.push_back(frame);
                    self.start_clock_if_ready(now);
                } else {
                    journal::unused(job.trace);
                }
            }
        }
    }

    /// Кадр, который пора показать, если он сменился.
    pub(super) fn take_picture(&mut self, now: Instant) -> Option<RenderedFrame> {
        if self.phase == PlaybackPhase::Playing {
            let at = self.position(now);
            let due = |frame: &RenderedFrame| {
                if self.rate > 0.0 {
                    frame.at <= at
                } else {
                    frame.at >= at
                }
            };
            while self.ready.front().is_some_and(due) {
                let missed = std::mem::replace(&mut self.fresh, self.ready.pop_front());
                if let Some(missed) = missed {
                    journal::skipped_by_window(&missed);
                }
                self.shown = self.fresh.as_ref().map(|frame| (self.content, frame.at));
                // Если пауза застанет именно его, новый кадр просить не станут: уточнят этот.
                let is_rough = self.fresh.as_ref().is_some_and(|frame| frame.is_rough);
                self.rough_since = is_rough.then_some(now);
            }
        }
        let frame = self.fresh.take()?;
        journal::handed(frame.trace, self.behind(&frame, now), self.frame_length());
        Some(frame)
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
