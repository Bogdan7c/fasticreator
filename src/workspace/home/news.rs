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
        self.cause = Some(match self.cause.take() {
            None => cause,
            Some(known) if known == cause => cause,
            // Один человек, несколько операций: новость его, но ни об одной из них в отдельности.
            Some(known) if known.client == cause.client => Cause {
                operation: None,
                ..cause
            },
            // Меняли разные люди — новость ничья.
            Some(_) => Cause::kernel(),
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{ClientId, OperationId};

    fn told(changes: &[Cause]) -> Cause {
        let mut news = News::default();
        for (version, cause) in changes.iter().enumerate() {
            news.add(&["theme"], version as u64, cause.clone());
        }
        news.take(Instant::now()).0
    }

    #[test]
    fn gathered_news_names_only_what_all_its_changes_share() {
        let by = |client, name: &str| {
            Cause::operation(ClientId(client), OperationId::new(name).unwrap())
        };
        assert_eq!(told(&[by(1, "a"), by(1, "a")]), by(1, "a"));
        assert_eq!(told(&[by(1, "a"), by(1, "b")]), Cause::client(ClientId(1)));
        assert_eq!(told(&[by(1, "a"), by(2, "b")]), Cause::kernel());
        assert_eq!(
            told(&[by(1, "a"), Cause::kernel(), by(1, "a")]),
            Cause::kernel()
        );
    }
}
