//! Что движок редактора пишет в общий журнал сверх кадров и звука: пересборка монтажа, расчёт физики и помощники — свои процессы.
//!
//! По записи на дело, а не на шаг: в цикле по телам, частицам и точкам здесь не пишут. Имён файлов и клипов нет, только числа и
//! коды; что они значат — в `docs/core/events.md`.
use media_engine::journal::LOOKED;
use std::time::Duration;
use trace::{Id, Label, Level, PlanTrace, Span, Subsystem, ThisThread, Value};

/// Монтаж собирают заново. Конец говорит, вышло ли из этого что-то новое.
pub static REBUILT: Label = Label::new(Subsystem::Timeline, Level::Telemetry, "timeline.rebuilt")
    .with_values(&["why", "result"]);
/// Мир посчитан или брошен.
pub static COUNTED: Label = Label::new(Subsystem::Physics, Level::Telemetry, "physics.counted")
    .with_values(&["steps", "reused", "waited", "result"]);
/// Записанные движения вытеснили из видеопамяти, а их снова просят.
pub static BROUGHT_BACK: Label =
    Label::new(Subsystem::Physics, Level::Telemetry, "physics.brought_back")
        .with_values(&["steps"]);
pub static PHYSICS_FAILED: Label = Label::new(Subsystem::Physics, Level::Events, "physics.failed");
/// Помощник — отдельный процесс — отработал.
pub static HELPER: Label =
    Label::new(Subsystem::Tools, Level::Telemetry, "tools.helper").with_values(&["kind", "result"]);
pub static HELPER_FAILED: Label =
    Label::new(Subsystem::Tools, Level::Events, "tools.helper_failed").with_values(&["kind"]);

/// Из-за чего монтаж собирают заново. Числа не переставляют: по ним читают и старые записи.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WhyRebuilt {
    Opened = 1,
    /// Вышла новая версия проекта.
    Edited = 2,
    /// Правку ещё ведут рукой: версия прежняя.
    UnderHand = 3,
    /// Служба досчитала то, от чего зависит картинка.
    Answered = 4,
    /// Попросили другой размер или вид рядом.
    Viewed = 5,
    /// На полках появилось готовое или пропал файл.
    Shelved = 6,
}

/// Пересборка, которая сейчас идёт. Бросить её раньше времени можно: тогда итога в записи не будет.
pub struct Rebuilding(Span<ThisThread>);

/// `causes` — версия, из-за которой монтаж устарел.
pub fn rebuilding(why: WhyRebuilt, plan: PlanTrace, causes: impl Into<Id>) -> Rebuilding {
    let span = trace::event(&REBUILT)
        .about(plan.plan)
        .caused_by(causes.into())
        .value(Value::code(why as i64))
        .start();
    Rebuilding(span)
}

impl Rebuilding {
    /// Картинка вышла та же: проигрыватель ничего не заметит.
    pub fn is_the_same(self) {
        self.told(1);
    }

    /// Новый монтаж отдан проигрывателю.
    pub fn is_handed_over(self) {
        self.told(2);
    }

    fn told(mut self, result: i64) {
        self.0.value(Value::code(result));
        self.0.end();
    }
}

/// Готовое, за которым обращается движок редактора. Номера продолжают список кешей `media-engine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// Посчитанный мир физики в памяти.
    World = 6,
    /// Собранный монтаж для чужой программы.
    Montage = 7,
}

/// Нашлось ли готовое.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sought {
    Found,
    Missed,
}

pub fn looked(store: Store, sought: Sought) {
    let (hits, misses) = match sought {
        Sought::Found => (1, 0),
        Sought::Missed => (0, 1),
    };
    trace::event(&LOOKED)
        .value(Value::code(store as i64))
        .value(Value::count(hits))
        .value(Value::count(misses))
        .sample();
}

/// Чем кончился расчёт мира. Итога нет вовсе — на мир перестали смотреть, и его бросили.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldIs {
    /// Досчитан до конца.
    Counted = 1,
    /// Взят с диска: считать не пришлось.
    Read = 2,
    Failed = 3,
}

/// Расчёт одного мира от первого шага до последнего.
pub struct Counting {
    span: Span<ThisThread>,
    waited: Duration,
}

/// Очередь дошла до мира, который простоял в ней `waited`.
pub fn counting(waited: Duration) -> Counting {
    let work = trace::JobId::fresh();
    Counting {
        span: trace::event(&COUNTED).about(work).start(),
        waited,
    }
}

impl Counting {
    /// `steps` — сколько шагов в мире всего, `reused` — сколько из них взято у прежнего мира.
    pub fn is_over(mut self, steps: usize, reused: usize, result: WorldIs) {
        self.span.value(Value::count(steps as u64));
        self.span.value(Value::count(reused as u64));
        self.span.value(Value::duration(self.waited));
        self.span.value(Value::code(result as i64));
        self.span.end();
        if result == WorldIs::Failed {
            trace::event(&PHYSICS_FAILED).send();
        }
    }
}

pub fn brought_back(steps: usize) {
    trace::event(&BROUGHT_BACK)
        .value(Value::count(steps as u64))
        .send();
}

/// Кто из помощников работал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Helper {
    Export = 1,
    /// Считает кадры и ответы впрок.
    CacheMaking = 2,
    /// Пробует незнакомый эффект.
    EffectTrial = 3,
}

/// Чем кончился помощник.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelperIs {
    Done = 1,
    Cancelled = 2,
    Failed = 3,
}

/// Помощник, которого запустили. Итог назовут, когда он выйдет; не назвали — он упал вместе с тем, кто его ждал.
pub struct HelperStory {
    span: Span<ThisThread>,
    kind: Helper,
}

pub fn helper(kind: Helper) -> HelperStory {
    let work = trace::JobId::fresh();
    let span = trace::event(&HELPER)
        .about(work)
        .value(Value::code(kind as i64))
        .start();
    HelperStory { span, kind }
}

impl HelperStory {
    pub fn is_over(mut self, result: HelperIs) {
        self.span.value(Value::code(result as i64));
        self.span.end();
        if result == HelperIs::Failed {
            trace::event(&HELPER_FAILED)
                .value(Value::code(self.kind as i64))
                .send();
        }
    }
}

/// Что о себе записал один поток: соседние проверки пишут в тот же журнал процесса.
#[cfg(test)]
pub(crate) mod heard {
    use std::{num::NonZeroUsize, time::Duration};
    use trace::{Label, Level, Limits, Record, Recorder, Subsystem};

    static LISTENED: Label = Label::thread(Subsystem::Tools, "test.listened");

    /// Записи этого потока за время `work`.
    pub fn while_doing<Done>(work: impl FnOnce() -> Done) -> (Done, Vec<Record>) {
        let journal = journal();
        trace::name_thread(&LISTENED);
        let since = journal.now();
        let done = work();
        let own = records(since).into_iter();
        let own = own.filter(|record| record.role == Some(&LISTENED));
        (done, own.collect())
    }

    /// Все записи процесса с этого мига.
    pub fn records(since: trace::Moment) -> Vec<Record> {
        let kept = journal().last(Duration::from_secs(600));
        let fresh = kept.records().filter(|record| record.written >= since);
        fresh.collect()
    }

    /// Журнал у процесса один: заводит его тот, кто пришёл первым.
    pub fn journal() -> &'static Recorder {
        if trace::installed().is_none() {
            let limits = Limits {
                memory_bytes: 256 << 20,
                records_per_thread: NonZeroUsize::new(1 << 13).unwrap(),
            };
            let own = Recorder::new(limits).unwrap();
            own.set_every_level(Level::Telemetry);
            // Соседняя проверка могла успеть раньше: тогда берётся её журнал.
            let _already = trace::install(own);
        }
        let journal = trace::installed().unwrap();
        journal.set_every_level(Level::Telemetry);
        journal
    }

    pub fn whole(record: &Record, name: &str) -> i64 {
        let value = record
            .value(name)
            .unwrap_or_else(|| panic!("нет числа {name}: {record:?}"));
        match value.number {
            trace::Number::Whole(number) => number,
            trace::Number::Real(_) => panic!("здесь только целые"),
        }
    }
}
