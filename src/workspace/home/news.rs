//! Рассказ клиентам о переменах настроек: первой говорят сразу, а следующие за ней копят. Ползунок под рукой меняет настройку
//! сотню раз, а клиенту важно, что она стала другой, и какой — он прочтёт сам.
use kernel::Cause;
use protocol::EventBody;
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

/// То, о чём ещё не рассказали.
#[derive(Debug, Default)]
pub(super) struct News {
    names: BTreeSet<&'static str>,
    version: u64,
    cause: Option<Cause>,
    told_at: Option<Instant>,
}

impl News {
    pub fn add(&mut self, names: &[&'static str], version: u64, cause: Cause) {
        self.names.extend(names);
        self.version = version;
        let is_same = self.cause.as_ref().is_none_or(|known| *known == cause);
        // Меняли разные люди — новость ничья.
        self.cause = Some(if is_same { cause } else { Cause::kernel() });
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Когда рассказывать. `None` — нечего.
    pub fn due(&self, every: Duration, now: Instant) -> Option<Instant> {
        let next = self.told_at.map_or(now, |told| told + every);
        (!self.is_empty()).then_some(next)
    }

    /// Отдаёт накопленное одной новостью. В ней имена и версия: значений в событиях не бывает.
    pub fn take(&mut self, now: Instant) -> (Cause, EventBody) {
        self.told_at = Some(now);
        let names = std::mem::take(&mut self.names).into_iter();
        let body = EventBody::SettingsChanged {
            names: names.map(str::to_owned).collect(),
            version: self.version,
        };
        (self.cause.take().unwrap_or_default(), body)
    }
}
