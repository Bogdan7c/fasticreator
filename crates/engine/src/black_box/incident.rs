//! Беда словами программы: что случилось и из-за чего. Читает рассказ рекордера и ничего не форматирует —
//! фразы для человека составляет окно.

use super::witness::maybe_milliseconds;
use recorder::{Entry, Explanation, Fired, FragmentId, Signal, Story, TriggerKind};
use serde::Serialize;
use std::time::Duration;

/// Причина названа, только если на неё приходится не меньше этой доли опоздания. Не настройка: это граница
/// между «вот из-за чего» и «ни один шаг опоздание не объясняет».
const LEADING_SHARE: u32 = 4;

/// Насколько порознь пишут об одной заминке. Не настройка: столько занимает догоняющая отправка после неё.
const BESIDE: Duration = Duration::from_millis(250);

/// Одна строка списка «что пошло не так».
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incident {
    pub id: FragmentId,
    /// Сколько прошло с беды.
    pub ago: Duration,
    /// Сколько ещё раз случилось то же самое рядом.
    pub repeats: u64,
    pub state: IncidentState,
    pub happening: Happening,
    pub cause: Cause,
    /// Часть времени вокруг беды не сохранилась.
    pub has_gaps: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentState {
    /// Время после беды ещё идёт: отчёта пока нет.
    StillRecording,
    Ready,
    /// Память выключена: время вокруг беды лежит только в файлах.
    OnDiskOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum Happening {
    /// Картинка простояла на `by` дольше своего. `None` — сама запись уже вытеснена.
    Stumble {
        #[serde(rename = "by_ms", serialize_with = "maybe_milliseconds")]
        by: Option<Duration>,
    },
    /// `None` — сама запись о кадре уже вытеснена.
    LateFrame {
        #[serde(rename = "by_ms", serialize_with = "maybe_milliseconds")]
        by: Option<Duration>,
    },
    PictureBehindSound {
        #[serde(rename = "by_ms", serialize_with = "maybe_milliseconds")]
        by: Option<Duration>,
    },
    VideoCardLost,
    SoundCardLost {
        #[serde(rename = "returned_after_ms", serialize_with = "maybe_milliseconds")]
        returned_after: Option<Duration>,
    },
    FrameFailed,
    ExportFailed,
    /// Физика не посчиталась: предметы в просмотре остались стоять.
    PhysicsFailed,
    CardRefused,
    MemoryRanOut,
    SomethingFailed,
    DeviceLost,
    AskedByPerson,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "found", rename_all = "snake_case")]
pub enum Cause {
    Step {
        step: Step,
        /// `false` — записей не хватает, чтобы утверждать наверняка.
        is_certain: bool,
    },
    NoSingleStep,
    /// Подробность «события»: длительностей нет, причину назвать не из чего.
    NeedsTimings,
    /// У такой беды причину по длительностям не ищут.
    NotSought,
}

/// Шаг работы, на который ушло больше всего времени. Имена меток — из `docs/core/events.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Drawing,
    CardBusy,
    NewEffect,
    ReadingFile,
    OpeningFile,
    TakingPicture,
    Processor,
    WindowAway,
    PictureThreadAway,
    Sound,
    Export,
    /// Следующий кадр долго рисовали, а на каком шаге — записи не говорят.
    FrameTookLong,
    /// Звуковая карта осталась без звука, и картинка ждала её.
    SoundStopped,
    /// Разом молчали окно и звук: стояла вся программа или машина.
    EditorStood,
    Other,
}

impl Step {
    fn of(label: &str) -> Self {
        match label {
            "card.pass" | "card.submit" | "card.wait" => Self::Drawing,
            "card.queued" => Self::CardBusy,
            "card.pipeline" => Self::NewEffect,
            "decoding.read" | "decoding.decode" => Self::ReadingFile,
            "decoding.open" | "decoding.open_ahead" | "decoding.wait_open" => Self::OpeningFile,
            "decoding.import" => Self::TakingPicture,
            "playback.frame.prepare" | "playback.frame.clip" => Self::Processor,
            "playback.window_away" => Self::WindowAway,
            "playback.thread_away" => Self::PictureThreadAway,
            name if name.starts_with("sound.") => Self::Sound,
            name if name.starts_with("export.") => Self::Export,
            _ => Self::Other,
        }
    }
}

/// То, что о беде говорит рассказ: меняется вместе с ним, а не со временем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Told {
    pub happening: Happening,
    pub cause: Cause,
    pub has_gaps: bool,
}

impl Told {
    /// Пока рассказа нет, известен только вид беды.
    pub fn only(kind: TriggerKind) -> Self {
        let happening = match kind {
            TriggerKind::Manual => Happening::AskedByPerson,
            TriggerKind::Error => Happening::SomethingFailed,
            TriggerKind::LongFrame => Happening::Stumble { by: None },
            TriggerKind::Desynchronization => Happening::PictureBehindSound { by: None },
            TriggerKind::MemoryShortage => Happening::MemoryRanOut,
            TriggerKind::DeviceLost => Happening::DeviceLost,
        };
        Self {
            happening,
            cause: Cause::NotSought,
            has_gaps: false,
        }
    }

    pub fn of(story: &Story, fired: Fired, signals: &[Signal]) -> Self {
        let mut told = Self::only(fired.kind);
        told.has_gaps = !story.losses().is_empty();
        // Запись, закрепившая фрагмент: рекордер называет временем срабатывания время её написания.
        let is_trigger = |entry: &&Entry| {
            let mut own = signals.iter().filter(|signal| signal.kind == fired.kind);
            entry.written == fired.at && own.any(|signal| signal.label.name() == entry.name())
        };
        let Some(entry) = story.entries().iter().find(is_trigger) else {
            return told;
        };
        match entry.name() {
            "playback.stumbled" => {
                let by = length(entry, "by");
                told.happening = Happening::Stumble { by };
                told.cause = cause_of_stumble(story, entry, by);
            }
            "playback.frame.late" => {
                let by = length(entry, "late_by");
                told.happening = Happening::LateFrame { by };
                told.cause = cause_of(story, entry, by);
            }
            "synchronization.drift" => {
                let by = length(entry, "by");
                told.happening = Happening::PictureBehindSound { by };
                told.cause = cause_of(story, entry, by);
            }
            "card.lost" => told.happening = Happening::VideoCardLost,
            "sound.card.lost" => {
                let returned = story.entries().iter().find(|later| {
                    later.name() == "sound.card.returned" && later.written > entry.written
                });
                told.happening = Happening::SoundCardLost {
                    returned_after: returned.and_then(|later| later.written.since(entry.written)),
                };
            }
            "playback.frame.failed" => told.happening = Happening::FrameFailed,
            "export.failed" => told.happening = Happening::ExportFailed,
            "physics.failed" => told.happening = Happening::PhysicsFailed,
            "card.refused" => told.happening = Happening::CardRefused,
            _ => {}
        }
        if matches!(told.cause, Cause::NoSingleStep | Cause::NeedsTimings)
            && let Some(stumble) = same_hitch(story, entry)
        {
            let by = length(stumble, "by");
            let cause = cause_of_stumble(story, stumble, by);
            if matches!(cause, Cause::Step { .. }) {
                told.happening = Happening::Stumble { by };
                told.cause = cause;
            }
        }
        told
    }
}

/// Длительность из записи. Знак рассинхрона не важен: отстать могут оба.
fn length(entry: &Entry, name: &str) -> Option<Duration> {
    match entry.value(name)?.number {
        trace::Number::Whole(nanoseconds) => Some(Duration::from_nanos(nanoseconds.unsigned_abs())),
        trace::Number::Real(_) => None,
    }
}

/// Заминка, частью которой был этот кадр. Об одной заморозке пишут и видеокарта, и проигрыватель, а закрепляет фрагмент
/// тот, кто успел раньше: знает причину чаще второй.
fn same_hitch<'a>(story: &'a Story, entry: &Entry) -> Option<&'a Entry> {
    let mut entries = story.entries().iter();
    entries.find(|stumble| {
        let around = length(stumble, "by").unwrap_or_default() + BESIDE;
        let apart = stumble.written.since(entry.written);
        let apart = apart.or_else(|| entry.written.since(stumble.written));
        stumble.name() == "playback.stumbled" && apart.is_some_and(|apart| apart <= around)
    })
}

/// Кого не было на месте, проигрыватель уже сказал сам: числа `why` описаны в `docs/core/events.md`. Долгий кадр
/// разбирается дальше по его записям.
fn cause_of_stumble(story: &Story, entry: &Entry, by: Option<Duration>) -> Cause {
    let why = entry.value("why").map(|value| value.number);
    let step = match why {
        Some(trace::Number::Whole(1)) => match cause_of(story, entry, by) {
            finer @ Cause::Step { .. } => return finer,
            Cause::NeedsTimings => return Cause::NeedsTimings,
            Cause::NoSingleStep | Cause::NotSought => Step::FrameTookLong,
        },
        Some(trace::Number::Whole(2)) => Step::WindowAway,
        Some(trace::Number::Whole(3)) => Step::PictureThreadAway,
        Some(trace::Number::Whole(4)) => Step::SoundStopped,
        Some(trace::Number::Whole(5)) => Step::EditorStood,
        _ => return Cause::NoSingleStep,
    };
    Cause::Step {
        step,
        is_certain: true,
    }
}

fn cause_of(story: &Story, entry: &Entry, late: Option<Duration>) -> Cause {
    let Some(about) = entry.subjects().next() else {
        return Cause::NoSingleStep;
    };
    let explanation: Explanation = story.explain(about);
    let needed = late.unwrap_or_default() / LEADING_SHARE;
    match explanation.delays.first() {
        Some(top) if Duration::from_nanos(top.own_ns) >= needed => Cause::Step {
            step: Step::of(top.entry.name()),
            is_certain: explanation.is_certain(),
        },
        None if !explanation.blind.is_empty() => Cause::NeedsTimings,
        _ => Cause::NoSingleStep,
    }
}
