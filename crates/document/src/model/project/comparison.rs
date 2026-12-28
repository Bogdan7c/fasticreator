//! Чем разошлись две работы, выросшие из одного документа: каждая перемена, чья она и о чём спор.
//!
//! Части те же, какими их берут по выбору ([`Pick::Part`](super::Pick::Part)), а споры — те же, что даст слияние. Поэтому
//! человек видит в сравнении ровно то, что потом сможет или не сможет принять.
use super::{Dispute, Project, Sides, choice::known_as};
use crate::model::{dispute::Unit, knowledge::Knowledge};
use std::collections::BTreeSet;

/// Чья перемена.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Whose {
    /// Обеих, и сойтись им нельзя.
    Disputed,
    Theirs,
    Ours,
    /// Обеих, и одинаковая.
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Difference {
    pub whose: Whose,
    /// Часть, которую поменяли. В споре — та, что у их стороны.
    pub unit: Unit,
    pub dispute: Option<Dispute>,
}

impl Sides<'_> {
    /// Все перемены: сперва споры, потом чужое, своё и одинаковое.
    pub fn differences(self, knowledge: &Knowledge) -> Vec<Difference> {
        let even = self.even_base();
        let start = Sides {
            base: even.as_ref().unwrap_or(self.base),
            ..self
        };
        let agreed = start.agreed_base(knowledge);
        let agreed = agreed.as_ref().unwrap_or(start.base);
        let apart = Sides {
            base: agreed,
            ..self
        };
        let disputes = apart.merge(knowledge).err().unwrap_or_default();
        let mut found = BTreeSet::new();
        let mut known = BTreeSet::new();
        for dispute in disputes {
            known.extend([known_as(dispute.ours), known_as(dispute.theirs)]);
            found.insert(Difference {
                whose: Whose::Disputed,
                unit: known_as(dispute.theirs),
                dispute: Some(dispute),
            });
        }
        let written = [
            (Whose::Theirs, self.theirs, agreed),
            (Whose::Ours, self.ours, agreed),
            (Whose::Both, agreed, start.base),
        ];
        for (whose, now, was) in written {
            let units = now.units_since(was).into_iter();
            // О части, о которой спорят, уже сказано, и сказано больше.
            let units = units.filter(|unit| !known.contains(unit));
            found.extend(units.map(|unit| Difference {
                whose,
                unit,
                dispute: None,
            }));
        }
        found.into_iter().collect()
    }
}

impl Project {
    /// Части, записанные с тех пор, как документ был `before`.
    fn units_since(&self, before: &Self) -> BTreeSet<Unit> {
        let claims = self.claims_since(before);
        let written = claims.iter().filter(|claim| claim.hold.is_write());
        written.map(|claim| known_as(claim.unit)).collect()
    }
}
