//! Счёт отданных байт. Он переживает правку выдачи: иначе, убавив предел, владелец выдал бы его ещё раз.
use super::{Entry, Folders, RealPath, Rights, Verdict};

/// Сколько байт ушло по выдачам с пределом. Без предела владелец считать не просил.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spending(Vec<Spent>);

#[derive(Clone, Debug)]
struct Spent {
    /// Выдача, какой она была, когда байты ушли.
    entry: Entry,
    bytes: u64,
    /// Такой выдачи у коннектора больше нет. Её счёт достаётся всем, кто действует в том же месте.
    is_inherited: bool,
}

/// Сколько и на какую выдачу записали. Пригодится, если отдать так и не вышло.
#[derive(Clone, Debug)]
pub(crate) struct Toll(Entry);

impl Rights {
    /// На какую выдачу лягут байты по этому решению. `None` — предела у неё нет, и счёта не ведут.
    pub(crate) fn toll(&self, verdict: Verdict) -> Option<Toll> {
        let deciding = self.entries.get(verdict.grant?)?;
        let is_counted = deciding.grant.scope.most_bytes.is_some();
        is_counted.then(|| Toll(deciding.clone()))
    }
}

impl Spending {
    /// Возвращает байты, которые до клиента не дошли. Владелец мог за это время поменять выдачу: счёт у её места прежний.
    pub(crate) fn give_back(&mut self, toll: &Toll, bytes: u64) {
        let mut known = self.0.iter_mut();
        if let Some(spent) = known.find(|spent| spent.entry.is_same_place(&toll.0)) {
            spent.bytes = spent.bytes.saturating_sub(bytes);
        }
    }

    pub(super) fn by(&self, entry: &Entry) -> u64 {
        let counted = self.0.iter().filter(|spent| {
            spent.entry.is_same_place(entry) || (spent.is_inherited && spent.entry.overlaps(entry))
        });
        counted.fold(0, |sum, spent| sum.saturating_add(spent.bytes))
    }

    pub(super) fn add(&mut self, entry: &Entry, bytes: u64) {
        let known = self
            .0
            .iter_mut()
            .find(|spent| spent.entry.is_same_place(entry));
        match known {
            Some(spent) => spent.bytes = spent.bytes.saturating_add(bytes),
            None => self.0.push(Spent {
                entry: entry.clone(),
                bytes,
                is_inherited: false,
            }),
        }
    }

    /// Владелец заменил выдачи.
    pub(crate) fn follow(&mut self, rights: &Rights) {
        for spent in &mut self.0 {
            let mut entries = rights.entries.iter();
            spent.is_inherited = !entries.any(|entry| spent.entry.is_same_place(entry));
        }
    }
}

impl Entry {
    /// Та же выдача, даже если у неё сменились предел и срок.
    fn is_same_place(&self, other: &Self) -> bool {
        let place = |entry: &Self| (entry.grant.right, entry.grant.decision);
        place(self) == place(other)
            && self.grant.scope.variants == other.grant.scope.variants
            && self.grant.scope.project == other.grant.scope.project
            && self.folders == other.folders
    }

    /// Есть ли место, где действуют обе.
    fn overlaps(&self, other: &Self) -> bool {
        let (ours, theirs) = (&self.grant.scope.variants, &other.grant.scope.variants);
        let is_variant_shared = ours.is_empty()
            || theirs.is_empty()
            || ours.iter().any(|variant| theirs.contains(variant));
        self.grant.right == other.grant.right
            && is_variant_shared
            && self.folders.overlap(&other.folders)
    }
}

impl Folders {
    fn overlap(&self, other: &Self) -> bool {
        let (
            Self::Inside {
                known: ours,
                some_unreadable: ours_unclear,
            },
            Self::Inside {
                known: theirs,
                some_unreadable: theirs_unclear,
            },
        ) = (self, other)
        else {
            return true;
        };
        // Непрочитанная папка могла быть любой.
        let is_unclear = *ours_unclear || *theirs_unclear;
        let is_nested = |our: &RealPath| {
            let mut theirs = theirs.iter();
            theirs.any(|their| our.is_inside(their) || their.is_inside(our))
        };
        is_unclear || ours.iter().any(is_nested)
    }
}
