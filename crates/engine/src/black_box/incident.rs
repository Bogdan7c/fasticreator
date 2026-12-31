//! Беда словами программы: что случилось и из-за чего. Читает рассказ рекордера и ничего не форматирует —
//! фразы для человека составляет окно.

use super::witness::maybe_milliseconds;
use recorder::{Entry, Explanation, Fired, FragmentId, Signal, Story, TriggerKind};
use serde::Serialize;
use std::time::Duration;
use trace::{FrameId, Id, PlanId};

/// Причина названа, только если на неё приходится не меньше этой доли опоздания. Не настройка: это граница
/// между «вот из-за чего» и «ни один шаг опоздание не объясняет».
const LEADING_SHARE: u32 = 4;

/// Насколько порознь пишут об одной заминке. Не настройка: столько занимает догоняющая отправка после неё. Близость сама ничего не
/// доказывает: по ней только ищут, на что это похоже.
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
    /// Момент сберегли, а отметить это рядом с записью на диске не вышло: перезапуска он не переживёт.
    pub is_unmarked: bool,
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
    /// Видеопамять почти кончилась: занята такая доля дозволенной, в процентах. `None` — сама запись уже вытеснена.
    MemoryAlmostFull {
        percent: Option<u32>,
    },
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
    /// Видеокарта долго рисовала: так говорят её собственные часы.
    Drawing,
    /// Процессор ждал драйвер или саму видеокарту. Чем она была занята, эти записи не говорят.
    DriverWait,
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
    pub(super) fn of(label: &str) -> Self {
        match label {
            // Время видеокарты берут только из её отметок, а стоял ли кто из-за неё, знает процессор.
            "card.pass" | "card.unnamed" => Self::Drawing,
            "card.submit" | "card.wait" | "card.read_marks" => Self::DriverWait,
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

impl Happening {
    /// Всё, что можно сказать, зная один только вид беды.
    pub const fn of(kind: TriggerKind) -> Self {
        match kind {
            TriggerKind::Manual => Self::AskedByPerson,
            TriggerKind::Error => Self::SomethingFailed,
            TriggerKind::LongFrame => Self::Stumble { by: None },
            TriggerKind::Desynchronization => Self::PictureBehindSound { by: None },
            TriggerKind::MemoryShortage => Self::MemoryAlmostFull { percent: None },
            TriggerKind::DeviceLost => Self::DeviceLost,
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
        Self {
            happening: Happening::of(kind),
            cause: Cause::NotSought,
            has_gaps: false,
        }
    }

    pub fn of(story: &Story, fired: Fired, signals: &[Signal]) -> Self {
        let mut told = Self::only(fired.kind);
        told.has_gaps = !story.losses().is_empty();
        let Some(entry) = trigger_of(story, fired, signals) else {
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
            "memory.exhausted" => told.happening = Happening::MemoryRanOut,
            "memory.filled" => {
                let percent = share(entry).map(|share| (share * 100.0).round() as u32);
                told.happening = Happening::MemoryAlmostFull { percent };
            }
            _ => {}
        }
        if matches!(told.cause, Cause::NoSingleStep | Cause::NeedsTimings) {
            told.learn_from(story, same_hitch(story, entry));
        }
        told
    }

    /// Берёт причину у заминки, о которой написал проигрыватель.
    fn learn_from(&mut self, story: &Story, hitch: Option<Hitch>) {
        let Some(Hitch { stumble, kinship }) = hitch else {
            return;
        };
        let by = length(stumble, "by");
        let Cause::Step { step, is_certain } = cause_of_stumble(story, stumble, by) else {
            return;
        };
        match kinship {
            Kinship::SameFrame => {
                self.happening = Happening::Stumble { by };
                self.cause = Cause::Step { step, is_certain };
            }
            // Могли быть и две разные беды подряд: говорят о той, что записана, а о причине — предположительно.
            Kinship::SamePlan => {
                self.cause = Cause::Step {
                    step,
                    is_certain: false,
                };
            }
        }
    }
}

/// Заминка, частью которой была другая запись.
struct Hitch<'a> {
    stumble: &'a Entry,
    kinship: Kinship,
}

enum Kinship {
    /// Обе записи — об одном кадре: это одно происшествие.
    SameFrame,
    /// Кадры разные, но одного плана и рядом по времени: похоже на одно, а доказать нечем.
    SamePlan,
}

/// Запись, закрепившая фрагмент: рекордер называет временем срабатывания время её написания. `None` — её вытеснили или
/// закрепляли рукой.
pub(super) fn trigger_of<'a>(
    story: &'a Story,
    fired: Fired,
    signals: &[Signal],
) -> Option<&'a Entry> {
    story.entries().iter().find(|entry| {
        let mut own = signals.iter().filter(|signal| signal.kind == fired.kind);
        entry.written == fired.at && own.any(|signal| signal.label.name() == entry.name())
    })
}

/// Длительность из записи. Знак рассинхрона не важен: отстать могут оба.
fn length(entry: &Entry, name: &str) -> Option<Duration> {
    match entry.value(name)?.number {
        trace::Number::Whole(nanoseconds) => Some(Duration::from_nanos(nanoseconds.unsigned_abs())),
        trace::Number::Real(_) => None,
    }
}

/// Доля дозволенного из записи о видеопамяти.
fn share(entry: &Entry) -> Option<f64> {
    match entry.value("share")?.number {
        trace::Number::Real(share) => Some(share),
        trace::Number::Whole(_) => None,
    }
}

/// Заминка, частью которой был этот кадр. Об одной заморозке пишут и видеокарта, и проигрыватель, а закрепляет фрагмент
/// тот, кто успел раньше: знает причину чаще второй. Общее у их записей — номер кадра, а не время.
fn same_hitch<'a>(story: &'a Story, entry: &Entry) -> Option<Hitch<'a>> {
    let frame = frame_of(entry)?;
    let entries = story.entries().iter();
    let stumbles = entries.filter(|other| other.name() == "playback.stumbled");
    let of_this_frame = stumbles.clone().find(|own| frame_of(own) == Some(frame));
    if let Some(stumble) = of_this_frame {
        let kinship = Kinship::SameFrame;
        return Some(Hitch { stumble, kinship });
    }
    let plan = plan_of(story, frame)?;
    let is_of_plan =
        |own: &&Entry| frame_of(own).and_then(|frame| plan_of(story, frame)) == Some(plan);
    let beside = stumbles.filter(is_of_plan).filter_map(|stumble| {
        let around = length(stumble, "by").unwrap_or_default() + BESIDE;
        let apart = stumble.written.since(entry.written);
        let apart = apart.or_else(|| entry.written.since(stumble.written))?;
        (apart <= around).then_some((apart, stumble))
    });
    let (_, stumble) = beside.min_by_key(|(apart, _)| *apart)?;
    let kinship = Kinship::SamePlan;
    Some(Hitch { stumble, kinship })
}

fn frame_of(entry: &Entry) -> Option<FrameId> {
    entry.subjects().find_map(|own| match own {
        Id::Frame(frame) => Some(frame),
        _ => None,
    })
}

/// План, по которому кадр заказали. `None` — записи о заказе уже нет.
fn plan_of(story: &Story, frame: FrameId) -> Option<PlanId> {
    let mut entries = story.entries().iter();
    let ordered = entries
        .find(|entry| entry.name() == "playback.frame.ordered" && frame_of(entry) == Some(frame))?;
    ordered.causes().find_map(|cause| match cause {
        Id::Plan(plan) => Some(plan),
        _ => None,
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
    // Спрашивают о самой записи, а не о её кадре: с кадром было и то, что этой беды вызвать не могло.
    let explanation: Explanation = story.explain(entry.id);
    let needed = late.unwrap_or_default() / LEADING_SHARE;
    // Шаг бывает и из многих отрезков: десять проходов по 3 мс держали кадр дольше, чем одно чтение в 5.
    match explanation.leading(|entry| Step::of(entry.name())) {
        Some(leading) if Duration::from_nanos(leading.length_ns) >= needed => Cause::Step {
            step: leading.kind,
            is_certain: leading.is_certain,
        },
        None if !explanation.blind.is_empty() => Cause::NeedsTimings,
        _ => Cause::NoSingleStep,
    }
}
