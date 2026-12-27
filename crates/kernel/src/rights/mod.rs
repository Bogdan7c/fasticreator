//! Права одного клиента: список выдач и решение по нему.
//!
//! Выдачи читаются сверху вниз, решает первая подошедшая, как в настройках брандмауэра. Поэтому «в эту папку
//! можно, об остальных спрашивай» — две строки, а не особый случай. Не подошла ни одна — нельзя.
mod need;
mod path;
mod questions;

pub use need::{Because, Need, Permit, Verdict};
pub use path::{DiskFiles, Files, PathProblem, RealPath};

pub(crate) use need::{Basis, forbidden};
pub(crate) use questions::{Found, Questions};

use protocol::{Decision, Grant, Refusal, Right, Scope, VariantId};
use std::path::Path;

/// Выдачи, у которых папки уже приведены к настоящим путям.
#[derive(Clone, Debug, Default)]
pub struct Rights {
    entries: Vec<Entry>,
    problems: Vec<FolderProblem>,
}

/// Папка из выдачи, которую не удалось прочитать. Разрешение на неё не действует, а запрет и вопрос
/// действуют на всё: неизвестно, что именно ими прикрыто.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderProblem {
    pub right: Right,
    pub folder: String,
    pub problem: PathProblem,
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    grant: Grant,
    folders: Folders,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Folders {
    Anywhere,
    Inside {
        known: Vec<RealPath>,
        some_unreadable: bool,
    },
}

/// Подходит ли выдача к действию.
enum Fit {
    Yes,
    /// Места не знаем. Разрешению этого мало, запрету и вопросу достаточно.
    Unsure,
    No(Because),
}

/// Сколько байт уже ушло по каждой выдаче с пределом. Счёт общий на все подключения одного коннектора:
/// переподключиться и начать сначала нельзя.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spending(Vec<(Grant, u64)>);

impl Spending {
    fn by(&self, grant: &Grant) -> u64 {
        let spent = self.0.iter().find(|(known, _)| known == grant);
        spent.map_or(0, |(_, bytes)| *bytes)
    }

    fn add(&mut self, grant: &Grant, bytes: u64) {
        match self.0.iter_mut().find(|(known, _)| known == grant) {
            Some((_, spent)) => *spent = spent.saturating_add(bytes),
            None => self.0.push((grant.clone(), bytes)),
        }
    }
}

impl Rights {
    /// Читает папки выдач с диска, поэтому зовётся до замка ядра.
    pub fn read(files: &dyn Files, grants: Vec<Grant>) -> Self {
        let mut rights = Self::default();
        for grant in grants {
            let folders = rights.read_folders(files, &grant);
            rights.entries.push(Entry { grant, folders });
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
        };
        Self {
            entries: Right::ALL.iter().map(entry).collect(),
            problems: Vec::new(),
        }
    }

    pub fn grants(&self) -> Vec<Grant> {
        let grants = self.entries.iter().map(|entry| entry.grant.clone());
        grants.collect()
    }

    /// Папки, которые не прочитались: их показывают владельцу.
    pub fn problems(&self) -> &[FolderProblem] {
        &self.problems
    }

    fn read_folders(&mut self, files: &dyn Files, grant: &Grant) -> Folders {
        if grant.scope.folders.is_empty() {
            return Folders::Anywhere;
        }
        let before = self.problems.len();
        let mut known = Vec::new();
        for folder in &grant.scope.folders {
            match RealPath::find(files, Path::new(folder)) {
                Ok(path) => known.push(path),
                Err(problem) => self.problems.push(FolderProblem {
                    right: grant.right,
                    folder: folder.clone(),
                    problem,
                }),
            }
        }
        Folders::Inside {
            known,
            some_unreadable: self.problems.len() > before,
        }
    }

    /// Действует ли ещё выданное разрешение. Байты посчитаны при выдаче и второй раз не считаются.
    pub(crate) fn honours(&self, permit: &Permit, unix_seconds: u64) -> Result<(), Refusal> {
        let need = permit.need.already_sent();
        let verdict = self.judge(&need, unix_seconds, &Spending::default());
        match (verdict.decision, permit.basis) {
            (Decision::Allow, _) | (Decision::Ask, Basis::Answer) => Ok(()),
            _ => Err(verdict.refusal(&need)),
        }
    }

    pub(crate) fn judge(&self, need: &Need, unix_seconds: u64, spent: &Spending) -> Verdict {
        let mut closest = Because::NotGranted;
        for (index, entry) in self.entries.iter().enumerate() {
            if entry.grant.right != need.right {
                continue;
            }
            let decision = entry.grant.decision;
            let applies = match entry.fit(need, unix_seconds, spent) {
                Fit::Yes => true,
                Fit::Unsure if decision == Decision::Allow => {
                    closest = closest.max(Because::PlaceNotNamed);
                    false
                }
                Fit::Unsure => true,
                Fit::No(why) => {
                    closest = closest.max(why);
                    false
                }
            };
            if applies {
                return Verdict {
                    decision,
                    because: match decision {
                        Decision::Allow => Because::Granted,
                        Decision::Ask => Because::MustAsk,
                        Decision::Deny => Because::Denied,
                    },
                    grant: Some(index),
                };
            }
        }
        Verdict {
            decision: Decision::Deny,
            because: closest,
            grant: None,
        }
    }

    /// Есть ли право хоть где-то: для новостей, которые ни к какому варианту не относятся.
    pub(crate) fn allows_somewhere(&self, right: Right, unix_seconds: u64) -> bool {
        self.entries
            .iter()
            .filter(|entry| entry.grant.right == right && !entry.is_expired(unix_seconds))
            .find(|entry| {
                entry.grant.decision == Decision::Allow || entry.grant.scope.variants.is_empty()
            })
            .is_some_and(|entry| entry.grant.decision == Decision::Allow)
    }

    /// Записывает отданные байты на ту выдачу, которая решила.
    pub(crate) fn spend(&self, verdict: Verdict, bytes: u64, spent: &mut Spending) {
        let deciding = verdict.grant.and_then(|index| self.entries.get(index));
        if let Some(entry) = deciding
            && entry.grant.scope.most_bytes.is_some()
        {
            spent.add(&entry.grant, bytes);
        }
    }

    /// Убирает закончившиеся выдачи. Отвечает, были ли такие.
    pub(crate) fn drop_expired(&mut self, unix_seconds: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| !entry.is_expired(unix_seconds));
        self.entries.len() != before
    }

    /// Когда закончится ближайшая из выдач.
    pub(crate) fn next_expiry(&self) -> Option<u64> {
        let limits = self.entries.iter().map(|entry| entry.grant.scope.until);
        limits.flatten().min()
    }
}

/// Равенство по смыслу: проблемы чтения — примечание, а не право.
impl PartialEq for Rights {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Entry {
    fn is_expired(&self, unix_seconds: u64) -> bool {
        self.grant
            .scope
            .until
            .is_some_and(|until| unix_seconds >= until)
    }

    fn fit(&self, need: &Need, unix_seconds: u64, spent: &Spending) -> Fit {
        if self.is_expired(unix_seconds) {
            return Fit::No(Because::Expired);
        }
        let variant = self.fit_variant(need.variant);
        let folder = self.fit_folder(need.path.as_ref());
        match (variant, folder) {
            (Fit::No(why), _) | (_, Fit::No(why)) => Fit::No(why),
            // Запрет не заканчивается оттого, что кончились байты.
            _ if self.grant.decision != Decision::Deny && self.is_over_bytes(need.bytes, spent) => {
                Fit::No(Because::BytesSpent)
            }
            (Fit::Yes, Fit::Yes) => Fit::Yes,
            _ => Fit::Unsure,
        }
    }

    fn fit_variant(&self, variant: Option<VariantId>) -> Fit {
        let allowed = &self.grant.scope.variants;
        match variant {
            _ if allowed.is_empty() => Fit::Yes,
            None => Fit::Unsure,
            Some(variant) if allowed.contains(&variant) => Fit::Yes,
            Some(_) => Fit::No(Because::OtherVariant),
        }
    }

    fn fit_folder(&self, path: Option<&RealPath>) -> Fit {
        let Folders::Inside {
            known,
            some_unreadable,
        } = &self.folders
        else {
            return Fit::Yes;
        };
        match path {
            None => Fit::Unsure,
            Some(path) if known.iter().any(|folder| path.is_inside(folder)) => Fit::Yes,
            Some(_) if *some_unreadable => Fit::Unsure,
            Some(_) => Fit::No(Because::OutsideFolders),
        }
    }

    fn is_over_bytes(&self, bytes: u64, spent: &Spending) -> bool {
        self.grant
            .scope
            .most_bytes
            .is_some_and(|most| spent.by(&self.grant).saturating_add(bytes) > most)
    }
}
