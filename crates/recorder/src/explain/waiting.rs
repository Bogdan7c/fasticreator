//! Кто кого ждал. Записи говорят «этот отрезок появился из-за того», а ждал ли он или был лишь заказан,
//! видно только по времени и по тому, как отрезки ссылаются друг на друга.
use super::Stretch;
use crate::entry::Period;
use std::time::Duration;
use trace::Id;

/// Отрезок с известным временем.
pub(super) struct Timed<'a> {
    pub stretch: Stretch<'a>,
    /// На часах процессора.
    pub period: Period,
    /// На сколько могут быть неверны его края.
    pub error_ns: u64,
}

/// Как отрезок назвал свою причину.
#[derive(Clone, Copy, Default)]
pub(super) struct Naming {
    /// Назвал саму работу, а не то, ради чего работают.
    pub is_work: bool,
    /// Назвал её, заканчиваясь, то есть уже зная, чем она кончилась.
    pub is_at_end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wait {
    /// Общее время ушло на ожидание причины.
    Waited(Period),
    NotWaited,
    /// Причина пережила отрезок, и ждал он её или был лишь заказан ради неё, по записям не видно.
    Unclear,
}

/// Работу ждут, а кадр, план и команду — исполняют.
pub(super) const fn is_work(id: Id) -> bool {
    match id {
        Id::Job(_) | Id::Submission(_) | Id::Event(_) => true,
        Id::Operation(_) | Id::Revision(_) | Id::Plan(_) | Id::Frame(_) | Id::Variant(_) => false,
    }
}

/// Результат отдают чуть раньше, чем закрывают отрезок, поэтому причина кончается и позже ожидания. Хвост
/// короче такой доли общего времени — ещё передача результата, а не самостоятельная жизнь. Человеку здесь
/// выбирать нечего: хвост длиннее не решается молча, а попадает в [`Wait::Unclear`].
const HANDOVER_SHARE: u64 = 10;

pub(super) fn wait(waiter: &Timed, cause: &Timed, naming: Naming) -> Wait {
    let Some(common) = cause.period.common(waiter.period) else {
        return Wait::NotWaited;
    };
    let waited = Wait::Waited(common);
    let error = Duration::from_nanos(waiter.error_ns.saturating_add(cause.error_ns));
    let handover = Duration::from_nanos(super::length(common) / HANDOVER_SHARE);
    let first_end = cause.period.to.min(waiter.period.to);
    let last_end = cause.period.to.max(waiter.period.to);
    let ended_together = last_end <= first_end + error + handover;
    let is_cause_first = cause.period.to < waiter.period.to
        || (cause.period.to == waiter.period.to && waiter.period.from <= cause.period.from);

    // Работа ссылается на заказавший её кадр, а ожидание этого кадра — на работу. Ждал тот, кто дольше, а
    // если кончились вместе — тот, кто назвал работу.
    if let Some(back) = cause.stretch.naming_of(&waiter.stretch) {
        let is_waiter = if ended_together && naming.is_work != back.is_work {
            naming.is_work
        } else {
            is_cause_first
        };
        return if is_waiter { waited } else { Wait::NotWaited };
    }
    if cause.period.to <= waiter.period.to + error {
        return waited;
    }
    if naming.is_at_end {
        return waited;
    }
    // Начавшееся позже породить отрезок не могло: он уже шёл.
    let began_later = cause.period.from > waiter.period.from + error;
    if !naming.is_work {
        // У кадра бывает много отрезков сразу, и какой из них имели в виду, не сказано.
        return if began_later {
            Wait::Unclear
        } else {
            Wait::NotWaited
        };
    }
    if ended_together || began_later {
        return waited;
    }
    let together = Duration::from_nanos(super::length(common));
    if cause.period.to <= waiter.period.to + together {
        Wait::Unclear
    } else {
        Wait::NotWaited
    }
}
