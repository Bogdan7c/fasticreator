//! Права одного клиента: то, что сказал владелец, и одно решение по нему.
//!
//! Строки читаются сверху вниз, решает первая подошедшая, как в настройках брандмауэра. Поэтому «в эту папку
//! можно, об остальных спрашивай» — две строки, а не особый случай. Не подошла ни одна — нельзя.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `entry` | Одна строка: где она действует и подходит ли к просьбе |
//! | `decide` | Одно решение о правах для всех: просьб, подписок, работ, снимка, окна |
//! | `personal` | Что владелец решил об одном подключении |
mod decide;
mod entry;
mod names;
mod need;
mod path;
mod personal;
mod questions;
mod spending;
#[cfg(test)]
mod tests;
mod warrant;

pub use decide::Ruling;
pub use entry::Origin;
pub use need::{Because, Deed, Need, Permit, Verdict, names_a_place};
pub use path::{DiskFiles, Files, PathProblem, RealPath};
pub use warrant::Warrant;

pub(crate) use decide::Effective;
pub(crate) use names::Names;
pub(crate) use need::{Basis, forbidden};
pub(crate) use personal::{Cap, Personal};
pub(crate) use questions::{Closed, Found, Questions};
pub(crate) use spending::{Spending, Toll};

use entry::{Entry, Folders};
use protocol::{Decision, Grant, Right, Scope};
use std::collections::BTreeSet;

/// Права коннектора, как их записал владелец. Складывает их только ядро.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Charter {
    /// Сказанное о самой программе. Своё слово о праве заменяет слово роли целиком, вместе с пределом, местом и сроком.
    pub own: Vec<Grant>,
    /// Выдачи надетой роли о том, о чём своих нет.
    pub role: Vec<Grant>,
    /// Общий срок, секунды от начала 1970 года: после него нет ничего, чем бы ни разрешили.
    pub until: Option<u64>,
    /// Папки программы: права на файлы действуют только в них. `None` — папок не называли (права выдали напрямую),
    /// и файлы открыты в папках самих строк.
    pub folders: Option<Vec<String>>,
}

/// Сложенные права: папки уже приведены к настоящим путям.
#[derive(Clone, Debug, Default)]
pub struct Rights {
    entries: Vec<Entry>,
    until: Option<u64>,
    problems: Vec<FolderProblem>,
    /// Проект, в котором они действуют сейчас. Пока права никому не выданы, его нет, и веток они не открывают.
    here: Names,
}

/// Папка из выдачи, которую не удалось прочитать. Что ею прикрыто, неизвестно: всё, что зависит от неё, закрыто.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderProblem {
    pub right: Right,
    pub folder: String,
    pub problem: PathProblem,
}

impl Rights {
    /// Права, выданные напрямую, без коннектора и роли.
    pub fn read(files: &dyn Files, grants: Vec<Grant>) -> Self {
        let charter = Charter {
            own: grants,
            ..Charter::default()
        };
        Self::read_charter(files, charter)
    }

    /// Складывает права коннектора. Читает папки с диска, поэтому зовётся до замка ядра.
    pub fn read_charter(files: &dyn Files, charter: Charter) -> Self {
        let mut rights = Self {
            until: charter.until,
            ..Self::default()
        };
        let spoken: BTreeSet<Right> = charter.own.iter().map(|own| own.right).collect();
        let own = charter.own.into_iter().map(|grant| (grant, Origin::Own));
        let role = charter.role.into_iter();
        let role = role.filter(|grant| !spoken.contains(&grant.right));
        let program = charter.folders.as_deref();
        for (grant, origin) in own.chain(role.map(|grant| (grant, Origin::Role))) {
            let folders = Folders::of(files, &grant, program, &mut rights.problems);
            rights.entries.push(Entry {
                grant,
                folders,
                origin,
            });
        }
        rights
    }

    /// Полный набор: у окна владельца те же проверки, что и у всех.
    pub fn everything() -> Self {
        let entry = |right: &Right| Entry {
            grant: Grant {
                right: *right,
                decision: Decision::Allow,
                scope: Scope::default(),
            },
            folders: Folders::Anywhere,
            origin: Origin::Own,
        };
        Self {
            entries: Right::ALL.iter().map(entry).collect(),
            ..Self::default()
        }
    }

    /// Выдачи, какими они действуют сейчас, без решений об отдельных клиентах.
    pub(crate) fn grants(&self, unix_seconds: u64) -> Vec<Grant> {
        self.plain(&Personal::default()).grants(unix_seconds)
    }

    /// Ответ по каждому праву, без счёта отданного и без решений об отдельных клиентах.
    pub fn rulings(&self, unix_seconds: u64) -> Vec<Ruling> {
        let personal = Personal::default();
        let spent = Spending::default();
        let effective = self.plain(&personal);
        let of_right = |right: &Right| effective.ruling(*right, unix_seconds, &spent);
        Right::ALL.iter().map(of_right).collect()
    }

    /// Что ядро ответило бы о праве в этом месте: без решений об отдельных подключениях и без счёта отданного.
    pub fn decision_at(
        &self,
        right: Right,
        path: Option<&RealPath>,
        unix_seconds: u64,
    ) -> Decision {
        let need = match path {
            Some(path) => Need::new(right).at(path.clone()),
            None => Need::new(right),
        };
        let personal = Personal::default();
        let verdict = self
            .plain(&personal)
            .judge(&need, unix_seconds, &Spending::default());
        verdict.decision
    }

    fn plain<'a>(&'a self, personal: &'a Personal) -> Effective<'a> {
        Effective {
            rights: self,
            personal,
        }
    }

    /// Вышел ли общий срок коннектора.
    fn is_over(&self, unix_seconds: u64) -> bool {
        self.until.is_some_and(|until| unix_seconds >= until)
    }

    /// С этого мига они действуют в проекте `here`.
    pub(crate) fn act_in(&mut self, here: &Names) {
        self.here = here.clone();
    }

    /// Права назвали, глядя на проект `here`: ветки в них — оттуда.
    pub(crate) fn sign(&mut self, here: &Names) {
        for entry in &mut self.entries {
            here.sign(&mut entry.grant);
        }
    }

    /// Папки, которые не прочитались: их показывают владельцу.
    pub fn problems(&self) -> &[FolderProblem] {
        &self.problems
    }

    /// Записывает отданные байты на ту выдачу, которая решила.
    pub(crate) fn spend(&self, verdict: Verdict, bytes: u64, spent: &mut Spending) {
        let deciding = verdict.grant.and_then(|index| self.entries.get(index));
        if let Some(entry) = deciding
            && entry.grant.scope.most_bytes.is_some()
        {
            spent.add(entry, bytes);
        }
    }

    /// Отличаются ли действующие выдачи в эти два мига.
    pub(crate) fn is_different_at(&self, earlier: u64, later: u64) -> bool {
        let mut entries = self.entries.iter();
        self.is_over(earlier) != self.is_over(later)
            || entries.any(|entry| entry.is_expired(earlier) != entry.is_expired(later))
    }

    /// Когда закончится ближайшая из ещё действующих выдач.
    pub(crate) fn next_expiry(&self, unix_seconds: u64) -> Option<u64> {
        let ends = self.entries.iter().map(|entry| entry.grant.scope.until);
        let ends = ends.chain([self.until]).flatten();
        ends.filter(|until| *until > unix_seconds).min()
    }
}
