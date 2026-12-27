//! Одна правка в нескольких видах графики: одно и то же новое зовётся во всех одинаково.
//!
//! Правку состава делают в основе и в каждом виде отдельно, и номеров у них уходит поровну не всегда: у клипа в одном виде
//! эффектов больше. Поэтому запоминают, что какой номер получило, и следующий вид берёт для того же самого тот же номер.
//! Новое, чего в других видах нет, получает номер, которого не получал никто.
use std::collections::BTreeMap;

/// Что пронумеровали: вид объекта и номер, с которого его скопировали. Скопированное узнают по нему, а сделанное заново —
/// по порядку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Issue {
    pub(super) sort: &'static str,
    pub(super) source: Option<u64>,
}

/// Номера, выданные одной правкой, и сколько из них уже взял вид, в котором её сейчас делают.
#[derive(Debug, Clone, Default)]
pub(super) struct Twins {
    given: BTreeMap<Issue, Vec<u64>>,
    taken: BTreeMap<Issue, usize>,
}

impl Twins {
    /// Правку делают в следующем виде: всё, что уже получило номер, получит его снова.
    pub(super) fn start_over(&mut self) {
        self.taken.clear();
    }

    /// Номер того же самого в другом виде. `None` — там этого не было.
    pub(super) fn known(&mut self, issue: Issue) -> Option<u64> {
        let taken = self.taken.entry(issue).or_default();
        let known = self.given.get(&issue)?.get(*taken).copied()?;
        *taken += 1;
        Some(known)
    }

    pub(super) fn give(&mut self, issue: Issue, number: u64) {
        self.given.entry(issue).or_default().push(number);
        *self.taken.entry(issue).or_default() += 1;
    }
}
