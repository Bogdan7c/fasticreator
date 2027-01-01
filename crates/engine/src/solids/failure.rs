//! Расчёт сорвался: видеокарта отказала или записи шагов не подошли телам.
//!
//! Плеер от этого не встаёт: предметы остаются там, где их застал отказ. Готовому ролику такое не годится, поэтому расчёт помнит, в какое
//! время ему верить нельзя, а журнал — почему.
use super::{
    actor::moment_of,
    track::{Course, REEL_STEPS},
};
use crate::{journal::PHYSICS_FAILED, model::physics::Broken};
use media_engine::error::EngineError;
use physics::PhysicsError;
use std::sync::atomic::{AtomicU64, Ordering};
use trace::{Causes, Value};

/// Сколько расчётов сорвалось с запуска программы: по номеру один сбой отличают от другого.
static BREAKS: AtomicU64 = AtomicU64::new(1);

/// Почему расчёт не вышел.
#[derive(Debug, thiserror::Error)]
pub(super) enum WorkError {
    #[error(transparent)]
    Physics(#[from] PhysicsError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    /// Не вышло обвести предмет, о который стукаются остальные.
    #[error("силуэт не снялся: {0}")]
    Silhouette(String),
}

/// Код причины «поток расчёта упал». Описан там же, где остальные.
const CRASHED: i64 = 3;

impl WorkError {
    /// Код причины в журнале. Описан в `docs/core/events.md` и не меняется.
    const fn code(&self) -> i64 {
        match self {
            Self::Physics(PhysicsError::Gpu(_)) | Self::Engine(_) => 0,
            Self::Physics(PhysicsError::Mismatch(_)) => 1,
            Self::Silhouette(_) => 2,
        }
    }
}

/// Велела ли проверка сорвать этот расчёт прямо сейчас.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn staged(course: &Course) -> Result<(), WorkError> {
    // Метка обязана лечь в программу: по ней проверки узнают, что сбои в ней есть.
    std::hint::black_box(on_purpose::MARK);
    let done = course.progress().steps().len();
    assert!(
        !course
            .world
            .names()
            .any(|name| on_purpose::is_crash(name, done)),
        "так велела проверка"
    );
    if course
        .world
        .names()
        .any(|name| on_purpose::is_due(name, done))
    {
        return Err(PhysicsError::Mismatch("так велела проверка".to_owned()).into());
    }
    Ok(())
}

#[cfg(not(any(test, feature = "test-support")))]
pub(super) const fn staged(_: &Course) -> Result<(), WorkError> {
    Ok(())
}

/// Проверкам нужен расчёт, который сорвался по-настоящему, посреди работы, а видеокарта отказывать по просьбе не умеет. Предмет с таким
/// именем срывает свой мир на названном шаге. В обычной сборке этого нет.
#[cfg(any(test, feature = "test-support"))]
pub mod on_purpose {
    use std::{
        collections::BTreeSet,
        sync::{Mutex, PoisonError},
    };

    /// По этим байтам проверки отличают программу с подставными сбоями ([`test_program`](crate::test_program)).
    pub const MARK: &str = "~fasticreator: подставные сбои физики";
    const ALWAYS: &str = "Физика сорвётся на шаге ";
    const ONCE: &str = "Физика один раз сорвётся на шаге ";
    const CRASH: &str = "Поток физики упадёт на шаге ";
    /// Имена, которые свой единственный сбой уже устроили.
    static DONE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

    /// Как назвать предмет. На нулевом шаге не соберутся и сами тела.
    pub fn named(step: usize) -> String {
        format!("{ALWAYS}{step}")
    }

    /// Со второго раза такой мир посчитают. `whose` отличает одну проверку от другой: имена помнит вся программа.
    pub fn once(step: usize, whose: &str) -> String {
        format!("{ONCE}{step} {whose}")
    }

    /// Такой мир роняет весь поток расчёта.
    pub fn crash(step: usize) -> String {
        format!("{CRASH}{step}")
    }

    pub(super) fn is_crash(name: &str, done: usize) -> bool {
        let step = name.strip_prefix(CRASH);
        step.and_then(|step| step.parse().ok())
            .is_some_and(|step: usize| done >= step)
    }

    pub(super) fn is_due(name: &str, done: usize) -> bool {
        let is_reached = |step: &str| step.parse().is_ok_and(|step: usize| done >= step);
        if let Some(step) = name.strip_prefix(ALWAYS) {
            return is_reached(step);
        }
        let step = name
            .strip_prefix(ONCE)
            .and_then(|own| own.split(' ').next());
        step.is_some_and(is_reached)
            && DONE
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(name.to_owned())
    }
}

/// Бросает расчёт. Подробности драйвера — в терминал владельца, вид беды — в журнал.
pub(super) fn settle(course: &Course, error: &WorkError, causes: &Causes) {
    eprintln!("Физика не посчиталась: {error}");
    write_down(course, error.code(), causes);
    course.give_up(next_number());
}

/// Поток расчёта упал, и бросил он всё сразу. `busy` — мир, который он считал. Ответ — номер сбоя, один на всех.
pub(super) fn crashed(busy: Option<(&Course, &Causes)>) -> u64 {
    if let Some((course, causes)) = busy {
        write_down(course, CRASHED, causes);
    }
    next_number()
}

fn next_number() -> u64 {
    BREAKS.fetch_add(1, Ordering::Relaxed)
}

fn write_down(course: &Course, because: i64, causes: &Causes) {
    let progress = course.progress();
    let done = progress.steps().len();
    let all = progress.layout().map_or(0, |layout| layout.steps());
    drop(progress);
    trace::event(&PHYSICS_FAILED)
        .caused_by_all(causes)
        .value(Value::code(because))
        .value(Value::count(done as u64))
        .value(Value::count(all as u64))
        .send();
}

/// Сорвался ли расчёт и когда телам нельзя верить: с первого шага, которого на ленте нет и уже не будет, и до конца мира. `None` — всё
/// на месте.
///
/// Считают это в миг вопроса, а не в миг сбоя: сорвавшийся расчёт не вернёт и того куска, который выбросят позже.
pub(super) fn broken(course: &Course) -> Option<Broken> {
    let progress = course.progress();
    let number = progress.break_number()?;
    let Some(layout) = progress.layout() else {
        // Тела не собрались вовсе.
        let over = course.world.reach();
        return Some(Broken { over, number });
    };
    let done = progress.steps().len();
    // Пока расчёт идёт, новых шагов ещё ждут: не вернулось только выброшенное.
    let uncounted = (progress.is_over() && done < layout.steps()).then_some(done);
    let missing = progress.first_missing_reel().map(|reel| reel * REEL_STEPS);
    let first = uncounted.into_iter().chain(missing).min()?;
    let over = moment_of(layout.first + first as i64)..moment_of(layout.last);
    Some(Broken { over, number })
}
