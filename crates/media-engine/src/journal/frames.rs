//! Путь кадра: заказан, собран, дорисован видеокартой, отдан окну. И всё, что пошло не так: опоздал, пропущен, не
//! понадобился.
use super::{absence, error_code, number};
use crate::{error::EngineError, playback::FramePurpose, time::MediaTime};
use gpu::{Gpu, Submission, Timing};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use trace::{
    FrameId, FrameTrace, Id, JobId, Label, Level, Number, PlanTrace, Span, Subsystem, ThisThread,
    Unit, Value,
};

/// Проигрыватель принял монтаж. Причины приехали вместе с ним.
pub static PLAN: Label = Label::new(Subsystem::Playback, Level::Events, "playback.plan");
pub static ORDERED: Label =
    Label::new(Subsystem::Playback, Level::Events, "playback.frame.ordered")
        .with_values(&["at", "purpose"]);
/// Вся работа процессора над кадром: файлы, буквы, описание проходов, отправка.
pub static PREPARE: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.frame.prepare",
);
/// Один клип кадра вместе с его эффектами.
pub static LAY: Label = Label::new(
    Subsystem::Playback,
    Level::FrameSnapshot,
    "playback.frame.clip",
)
.with_values(&["clip"]);
/// Видеокарта кадр дорисовала.
pub static READY: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.frame.ready",
)
.with_values(&["error"]);
/// Кадр готов позже мгновения, в которое его должны были увидеть.
pub static LATE: Label = Label::new(Subsystem::Playback, Level::Events, "playback.frame.late")
    .with_values(&["late_by", "error"]);
/// Кадры, которых человек не увидел.
pub static SKIPPED: Label =
    Label::new(Subsystem::Playback, Level::Events, "playback.frame.skipped")
        .with_values(&["frames", "at", "why"]);
/// Картинка идущей игры простояла на экране дольше, чем длится кадр: заминка, которую видит человек. Пропавших кадров
/// при этом может и не быть: когда замолкает звук, монтаж стоит вместе с картинкой.
pub static STUMBLED: Label =
    Label::new(Subsystem::Playback, Level::Events, "playback.stumbled").with_values(&["by", "why"]);
pub static FAILED: Label =
    Label::new(Subsystem::Playback, Level::Events, "playback.frame.failed").with_values(&["code"]);
/// Окно забрало кадр. Увидел ли его человек, знает только показ: `card.present.*`.
pub static HANDED: Label = Label::new(Subsystem::Playback, Level::Events, "playback.frame.handed")
    .with_values(&["behind"]);
/// Кадр нарисован зря: прыгнули, остановились или изменили монтаж.
pub static UNUSED: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.frame.unused",
);
/// Сколько кадров нарисовано впрок.
pub static READY_FRAMES: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.ready_frames",
)
.with_values(&["frames"]);
/// Готовый кадр уже пора было показать, а окно за ним не приходило. Пишется, только если это длилось не меньше кадра.
pub static WINDOW_AWAY: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.window_away",
);
/// Поток картинки занимался не кадрами, хотя место впрок было: ждал замка, открывал файлы или ему не дали процессор.
/// Пишется, только если за это время пропали кадры.
pub static PICTURE_AWAY: Label = Label::new(
    Subsystem::Playback,
    Level::Telemetry,
    "playback.thread_away",
);
/// Картинка отстала от звука не меньше чем на кадр.
pub static DRIFT: Label = Label::new(
    Subsystem::Synchronization,
    Level::Events,
    "synchronization.drift",
)
.with_values(&["by"]);
/// Часы ушли вперёд быстрее самого времени, и мгновения кадров прошли, не начавшись. Пишется, если кадры из-за этого пропали: успеть за такими
/// часами не мог никто.
pub static CLOCK_AHEAD: Label = Label::new(
    Subsystem::Synchronization,
    Level::Events,
    "synchronization.clock_ahead",
);

pub(crate) fn planned(plan: &PlanTrace) {
    trace::event(&PLAN)
        .about(plan.plan)
        .caused_by_all(&plan.causes)
        .send();
}

pub(crate) fn ordered(
    frame: FrameTrace,
    at: MediaTime,
    purpose: FramePurpose,
    ready_frames: usize,
) {
    let purpose = match purpose {
        FramePurpose::Playing => 1,
        FramePurpose::Still => 2,
        FramePurpose::ExactStill => 3,
    };
    trace::event(&ORDERED)
        .about(frame.frame)
        .caused_by(frame.plan)
        .value(Value::ticks(at.ticks()))
        .value(Value::code(purpose))
        .send();
    trace::event(&READY_FRAMES)
        .value(number(ready_frames))
        .sample();
}

/// Процессор взялся за кадр. Части этой работы пишут о её внутреннем номере, а она называет причиной его.
pub(crate) fn preparing(frame: FrameTrace) -> Span<ThisThread> {
    trace::event(&PREPARE)
        .about(frame.frame)
        .about(frame.work)
        .caused_by(frame.work)
        .start()
}

/// Клип внутри кадра. `None` — таких подробностей не просили.
pub(crate) fn laying(frame: FrameTrace, clip: u64) -> Option<(Span<ThisThread>, FrameTrace)> {
    trace::is_recorded(&LAY).then(|| {
        let inside = JobId::fresh();
        let span = trace::event(&LAY)
            .about(frame.work)
            .about(inside)
            .caused_by(inside)
            .value(Value::count(clip))
            .start();
        (span, frame.inside(inside))
    })
}

pub(crate) fn failed(frame: FrameTrace, error: &EngineError) {
    trace::event(&FAILED)
        .about(frame.frame)
        .value(error_code(error))
        .send();
}

/// Почему человек не увидел кадров.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhySkipped {
    /// Их мгновения прошли, пока рисовали этот кадр.
    Drawing(Option<FrameId>),
    /// Кадр был готов, но окно пришло, когда настала очередь следующего. Внутри — отсутствие окна, если о нём записано.
    TakenLate(Option<JobId>),
    /// Рисовать было некуда: запас полон, а окно за ним не приходило.
    WindowAway(Option<JobId>),
    /// Место было, но поток картинки занимался не кадрами.
    ThreadAway {
        from: Instant,
        until: Instant,
        /// Работа, за которой его видели последней: по ней находят, что держало его на самом деле.
        after: Option<JobId>,
    },
    /// Часы ушли вперёд быстрее самого времени: успеть за ними не мог никто.
    ClockLeapt {
        /// К этому мигу они уже ушли.
        by: Instant,
    },
}

impl WhySkipped {
    /// Числа не переставляют: по ним читают и старые записи.
    const fn code(self) -> i64 {
        match self {
            Self::Drawing(_) => 1,
            Self::TakenLate(_) => 2,
            Self::WindowAway(_) => 3,
            Self::ThreadAway { .. } => 4,
            Self::ClockLeapt { .. } => 5,
        }
    }
}

/// Кадры, пропавшие по одной причине.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Skip {
    pub(crate) frames: u64,
    pub(crate) why: WhySkipped,
}

/// Что держало картинку.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WhyStood {
    /// Следующий кадр долго рисовали.
    Drawing = 1,
    /// Окно не приходило за кадром.
    WindowAway = 2,
    /// Поток картинки долго не брался за кадр.
    PictureBusy = 3,
    /// Звуковая карта осталась без звука: часы ушли назад, и картинка ждала их.
    SoundStopped = 4,
    /// Разом молчали и окно, и звук: стояла вся программа или вся машина.
    EditorStood = 5,
    /// Кадр был готов, окно приходило, а часы до него не доходили.
    Unknown = 6,
}

/// Заминка: на сколько дольше своего картинка простояла и почему.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stumble {
    pub(crate) by: Duration,
    pub(crate) why: WhyStood,
}

/// `frame` — тот, что прервал заминку.
pub(crate) fn stumbled(frame: FrameTrace, stumble: Stumble, window_away: Option<JobId>) {
    trace::event(&STUMBLED)
        .about(frame.frame)
        .caused_by(window_away)
        .value(Value::duration(stumble.by))
        .value(Value::code(stumble.why as i64))
        .send();
}

/// `frame` — сам пропавший, если его успели нарисовать, иначе первый нарисованный после пропавших.
pub(crate) fn skipped(frame: FrameTrace, at: MediaTime, skip: Skip) {
    // Ушедшие вперёд часы тоже называют: промолчи запись о них, виноватым сочли бы её собственный кадр, а за него взялись уже потом.
    let culprit: Option<Id> = match skip.why {
        WhySkipped::Drawing(previous) => previous.map(Id::from),
        WhySkipped::TakenLate(away) | WhySkipped::WindowAway(away) => away.map(Id::from),
        WhySkipped::ThreadAway { from, until, after } => {
            absence(&PICTURE_AWAY, from, until, after).map(Id::from)
        }
        WhySkipped::ClockLeapt { by } => trace::event(&CLOCK_AHEAD).at(by).send().map(Id::from),
    };
    trace::event(&SKIPPED)
        .about(frame.frame)
        .caused_by(culprit)
        .value(Value::count(skip.frames))
        .value(Value::ticks(at.ticks()))
        .value(Value::code(skip.why.code()))
        .send();
}

/// Окна не было с `from` до `until`, хотя готовый кадр уже ждал. Ответ — причина для всего, что из-за этого вышло.
pub(crate) fn window_away(from: Instant, until: Instant) -> Option<JobId> {
    absence(&WINDOW_AWAY, from, until, None)
}

pub(crate) fn unused(frame: FrameTrace) {
    trace::event(&UNUSED).about(frame.frame).send();
}

/// Окно забрало кадр. `behind` — на сколько позже его мгновения; у кадра паузы такого мгновения нет. `window_away` —
/// отсутствие окна, если дело в нём.
pub(crate) fn handed(frame: FrameTrace, behind: Option<Duration>, window_away: Option<JobId>) {
    let mut record = trace::event(&HANDED);
    let mut record = record
        .about(frame.frame)
        .caused_by(frame.submission)
        .caused_by(window_away);
    if let Some(behind) = behind {
        record = record.value(Value::duration(behind));
    }
    record.send();
}

/// Окно забрало кадр так поздно, что это видно глазом.
pub(crate) fn drifted(frame: FrameTrace, by: Duration, window_away: Option<JobId>) {
    trace::event(&DRIFT)
        .about(frame.frame)
        .caused_by(window_away)
        .value(Value::duration(by))
        .send();
}

/// Столько кадров видеокарта не успевает накопить: за четыре секунды молчания драйвер сбрасывает её сам. Сверх этого
/// новые кадры не запоминают: сильнее всего опоздали старые.
const MOST_FOLLOWED: usize = 256;

/// Мгновение и на сколько оно может быть неверно.
#[derive(Clone, Copy)]
struct Known {
    at: Instant,
    error: Duration,
}

struct Waiting {
    frame: FrameTrace,
    submission: Submission,
    at: MediaTime,
    /// Пуск, которому принадлежит кадр. `None` — кадр паузы, опоздать он не может.
    start: Option<u64>,
    since: Instant,
    /// Когда она закончила.
    finished: Option<Known>,
}

/// Следит за кадрами, которые процессор уже отдал видеокарте. Успел ли кадр, видно, только когда та закончит, а она
/// заканчивает и после того, как его забрало окно.
pub(crate) struct FrameWatch {
    gpu: Gpu,
    waiting: VecDeque<Waiting>,
    /// Когда видеокарту в последний раз заставали за первым из них, а значит, и за остальными.
    unfinished_at: Option<Instant>,
}

impl FrameWatch {
    pub(crate) fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            waiting: VecDeque::with_capacity(MOST_FOLLOWED),
            unfinished_at: None,
        }
    }

    pub(crate) fn follow(
        &mut self,
        frame: FrameTrace,
        submission: Submission,
        at: MediaTime,
        start: Option<u64>,
    ) {
        let is_wanted = trace::is_recorded(&READY) || start.is_some() && trace::is_recorded(&LATE);
        if !is_wanted || self.waiting.len() == MOST_FOLLOWED {
            return;
        }
        self.waiting.push_back(Waiting {
            frame,
            submission,
            at,
            start,
            since: Instant::now(),
            finished: None,
        });
    }

    /// Есть ли кадры, конца которых ещё не видели.
    pub(crate) fn is_busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Видеокарта сказала, когда закончила эту работу.
    pub(crate) fn measured(&mut self, timing: &Timing) {
        let mut waiting = self.waiting.iter_mut();
        let Some(mine) = waiting.find(|frame| frame.submission == timing.submission) else {
            return;
        };
        // Часы видеокарты бывают и неизвестны: тогда остаётся то, что заметил процессор.
        if let Some(end) = timing.finished() {
            mine.finished = Some(Known {
                at: end.at,
                error: end.uncertainty,
            });
        }
    }

    /// Замечает законченное. Отвечает, есть ли среди него то, о чём видеокарта ещё не рассказала: уборка принесёт замеры.
    pub(crate) fn notice(&mut self) -> bool {
        let now = Instant::now();
        let mut lacks_time = false;
        // Полоса заканчивает работу по порядку: за первым незаконченным смотреть нечего.
        for frame in self
            .waiting
            .iter_mut()
            .filter(|frame| frame.finished.is_none())
        {
            match self.gpu.is_finished(frame.submission) {
                Ok(true) => {
                    lacks_time = true;
                    let seen_busy = self
                        .unfinished_at
                        .map_or(frame.since, |at| at.max(frame.since));
                    frame.finished = Some(Known {
                        at: now,
                        error: now.saturating_duration_since(seen_busy),
                    });
                }
                Ok(false) => {
                    self.unfinished_at = Some(now);
                    return lacks_time;
                }
                // О потере видеокарты уже сказала она сама, а у этих кадров конца не будет.
                Err(_) => {
                    self.waiting.clear();
                    return false;
                }
            }
        }
        lacks_time
    }

    /// Рассказывает о дорисованных кадрах. `due` — когда кадр этого пуска обязан быть виден; `None` — пуск уже другой
    /// или часы стоят.
    pub(crate) fn tell(&mut self, due: impl Fn(u64, MediaTime) -> Option<Instant>) {
        while let Some(frame) = self.waiting.front() {
            let Some(Known { at, error }) = frame.finished else {
                return;
            };
            let submission = self.gpu.numbered(frame.submission);
            trace::event(&READY)
                .about(frame.frame.frame)
                .caused_by(submission)
                .at(at)
                .value(Value::duration(error))
                .send();
            let due = frame.start.and_then(|start| due(start, frame.at));
            let late_by = due.and_then(|due| at.checked_duration_since(due));
            if let Some(late_by) = late_by.filter(|late_by| !late_by.is_zero()) {
                trace::event(&LATE)
                    .about(frame.frame.frame)
                    .caused_by(submission)
                    .at(at)
                    .value(Value::duration(late_by))
                    .value(Value::duration(error))
                    .send();
            }
            self.waiting.pop_front();
        }
    }
}

/// Отставание со знаком: часы прыгают в обе стороны.
pub(super) const fn signed(nanoseconds: i64) -> Value {
    Value::new(Number::Whole(nanoseconds), Unit::Nanoseconds)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::test_support::own_gpu;
    use gpu::{ComputeSpec, Dispatch, Purpose, TimingFeed};

    const PATIENCE: Duration = Duration::from_secs(20);

    /// В работе кадра подписывают не всё. Успел ли он, судят по концу всей работы, а не последнего подписанного прохода.
    #[test]
    fn a_frame_is_finished_only_when_all_its_work_is() {
        let gpu = own_gpu();
        let spec = ComputeSpec {
            label: "труд",
            wgsl: "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
var<immediate> rounds: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds; round++) { number = number * 1664525u + 1013904223u; }
    numbers[id.x] = number;
}",
            entry: "main",
        };
        let pipeline = gpu.create_compute_pipeline(&spec).unwrap();
        let numbers = gpu.create_storage(Purpose::Simulation, 1024 * 4).unwrap();
        let feed = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
        let mut work = gpu.recorder().unwrap();
        for (rounds, label) in [(100u32, Some("подписано")), (400_000, None)] {
            let span = label.map(|label| work.begin_span(label));
            let toil = Dispatch {
                pipeline: &pipeline,
                textures: &[],
                buffers: &[&numbers],
                parameters: &rounds.to_le_bytes(),
                groups: [1024 / 64, 1, 1],
            };
            work.dispatch(&toil).unwrap();
            span.into_iter().for_each(|span| work.end_span(span));
        }
        let submission = work.submit().unwrap();
        let mut watch = FrameWatch::new(gpu.clone());
        watch.waiting.push_back(Waiting {
            frame: FrameTrace::ordered(None),
            submission,
            at: MediaTime::ZERO,
            start: None,
            since: Instant::now(),
            finished: None,
        });
        gpu.wait(submission, PATIENCE).unwrap();
        let timings = feed.take().timings;
        watch.measured(&timings[0]);

        let known = watch.waiting[0].finished.unwrap();
        let span = &timings[0].spans[0];
        let named = timings[0].moments(span).unwrap();
        // Подписанная часть в тысячи раз легче остальной.
        let after = known.at.saturating_duration_since(named.end.at);
        let own = named.end.at.saturating_duration_since(named.begin.at);
        assert!(after > own, "{after:?} после {own:?}");
    }
}
