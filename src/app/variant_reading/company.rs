//! Появившееся не само по себе, а ради клипа.
use super::Loose;
use protocol::{Difference, ObjectId, ObjectKind, Sequence, Unit};
use std::collections::{BTreeMap, HashSet};

/// Появившееся вместе с клипами: их дорожки, файлы, графика с её внутренностями, инструменты с нотами.
#[derive(Default)]
pub(super) struct Company {
    /// По имени хозяина — он сам и всё, что внутри.
    units: BTreeMap<String, Vec<Difference>>,
    claimed: HashSet<String>,
}

impl Company {
    pub(super) fn of(taken: &[Loose<'_>]) -> Self {
        let mut own = Self::default();
        let added = || taken.iter().filter(|one| one.is_added());
        let is_host = |one: &&Loose<'_>, kinds: &[ObjectKind]| kinds.contains(&one.object().kind());
        for one in added().filter(|one| is_host(one, &[ObjectKind::Compound])) {
            own.host(one);
        }
        let others = [
            ObjectKind::Track,
            ObjectKind::Media,
            ObjectKind::Instrument,
            ObjectKind::Pattern,
        ];
        for one in added().filter(|one| is_host(one, &others)) {
            // Дорожка внутри новой графики — уже её часть, а не чья-то ещё.
            let name = inside(&one.difference.unit);
            if name.is_none_or(|name| !own.units.contains_key(&name)) {
                own.host(one);
            }
        }
        for one in taken {
            let name = inside(&one.difference.unit);
            let Some(units) = name.and_then(|name| own.units.get_mut(&name)) else {
                continue;
            };
            if !units.iter().any(|known| known.unit == one.difference.unit) {
                units.push(one.difference.clone());
            }
        }
        own
    }

    fn host(&mut self, one: &Loose<'_>) {
        let units = self.units.entry(one.object().to_string()).or_default();
        units.push(one.difference.clone());
    }

    /// Стоит ли эта перемена в чьей-то компании.
    pub(super) fn has(&self, one: &Loose<'_>) -> bool {
        let is_own = one.is_added() && self.units.contains_key(&one.object().to_string());
        is_own || inside(&one.difference.unit).is_some_and(|name| self.units.contains_key(&name))
    }

    pub(super) fn claim(&mut self, name: &ObjectId) -> impl Iterator<Item = Unit> {
        let name = name.to_string();
        let units = self.units.get(&name).cloned().unwrap_or_default();
        self.claimed.insert(name);
        units.into_iter().map(|own| own.unit)
    }

    /// Хозяева, с которыми никто не поехал. У каждого первым записан он сам.
    pub(super) fn unclaimed(&self) -> Vec<Difference> {
        let units = self.units.iter();
        let left = units.filter(|(name, _)| !self.claimed.contains(*name));
        left.filter_map(|(_, units)| units.first().cloned())
            .collect()
    }
}

/// Графика, внутри которой это лежит.
fn inside(unit: &Unit) -> Option<String> {
    match unit.place.sequence {
        Sequence::Compound(compound) => Some(ObjectId::Compound(compound).to_string()),
        Sequence::Root | Sequence::New(_) => None,
    }
}
