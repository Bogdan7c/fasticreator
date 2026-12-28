//! Что на самом деле войдёт, если принять отмеченное.
//!
//! Перемены живут не порознь: дорожку не убрать, пока на ней остаётся клип. Спорят тогда две галочки, и права та, что тронута
//! рукой. Снятая сильнее соседней, которую никто не трогал: та остаётся в ветке вместе с ней. Поставленная сильнее снятой
//! раньше: нужное ей едет следом.
//!
//! Чего без чего нет, знает ядро. План составляет ему просьбы и по ответам меняет себя, пока просьба не совпадёт с итогом.
use super::{ChangeRow, Comparison};
use protocol::{AcceptWork, Choice, EditMode, Pick, Unit, VariantId};
use std::{collections::HashSet, sync::Arc};

/// Как строка стоит в выборе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stand {
    /// Берут, хотя рукой её не трогали.
    Usual,
    /// Галочку поставили рукой.
    Insisted,
    /// Галочку сняли рукой.
    Refused,
    /// Сняли рукой, но без неё не живёт поставленная.
    Dragged,
    /// Не живёт без снятой и остаётся вместе с ней.
    Stays,
}

impl Stand {
    const fn is_taken(self) -> bool {
        matches!(self, Self::Usual | Self::Insisted | Self::Dragged)
    }
}

/// Выбор человека на один миг: примеряют его в другом потоке.
#[derive(Debug, Clone)]
pub struct Plan {
    comparison: Arc<Comparison>,
    /// По одному на строку, в порядке показа.
    stands: Vec<Stand>,
    /// Споры в пользу ветки и споры, где оставили своё.
    won: Vec<Unit>,
    kept: Vec<Unit>,
}

/// Часть без имени ветки: ядро называет её то в одной, то в другой.
fn anywhere(unit: &Unit) -> Unit {
    let mut unit = unit.clone();
    unit.place.variant = VariantId::MAIN;
    unit
}

fn rows_of(comparison: &Comparison) -> impl Iterator<Item = &ChangeRow> {
    comparison.objects.iter().flat_map(|object| &object.rows)
}

impl Plan {
    pub(super) fn new(
        comparison: &Arc<Comparison>,
        stand_of: impl Fn(&ChangeRow) -> Stand,
        won: Vec<Unit>,
        kept: Vec<Unit>,
    ) -> Self {
        let rows = || rows_of(comparison);
        let refused = rows().filter(|row| stand_of(row) == Stand::Refused);
        let refused: HashSet<&Unit> = refused.flat_map(|row| &row.units).collect();
        let stands = rows().map(|row| match stand_of(row) {
            // Последний клип унёс бы с собой и дорожку, которую решили сохранить.
            Stand::Usual if row.empties.iter().any(|unit| refused.contains(unit)) => Stand::Stays,
            own => own,
        });
        Self {
            stands: stands.collect(),
            comparison: Arc::clone(comparison),
            won,
            kept,
        }
    }

    /// Откуда берут и куда.
    pub fn branches(&self) -> (VariantId, VariantId) {
        (self.comparison.from, self.comparison.into)
    }

    fn rows(&self) -> impl Iterator<Item = (Stand, &ChangeRow)> {
        self.stands.iter().copied().zip(rows_of(&self.comparison))
    }

    /// Просьба, по которой узнают, что нужно отмеченному рукой. `None` — спорить ему не с чем.
    pub fn insisted(&self) -> Option<AcceptWork> {
        let has_refused = self.rows().any(|(stand, _)| stand == Stand::Refused);
        let insisted = self.rows().filter(|(stand, _)| *stand == Stand::Insisted);
        let insisted = insisted.flat_map(|(_, row)| row.whole());
        let picks = parts(insisted.chain(&self.won));
        (has_refused && !picks.is_empty()).then(|| self.asking(Choice::Only(picks)))
    }

    /// Едет ли что-то из снятого следом за отмеченным: такие части и отдают.
    pub fn drag(&mut self, pulled: &[Unit]) -> Vec<Unit> {
        self.turn(pulled, |stand| stand == Stand::Refused, Stand::Dragged);
        self.unasked(pulled)
    }

    /// Те из частей, с которых человек галочку снял.
    pub fn unasked(&self, units: &[Unit]) -> Vec<Unit> {
        let is_refused = |stand| matches!(stand, Stand::Refused | Stand::Dragged);
        let refused = self.rows().filter(|(stand, _)| is_refused(*stand));
        let refused: HashSet<Unit> = refused
            .flat_map(|(_, row)| &row.units)
            .map(anywhere)
            .collect();
        let units = units.iter();
        units
            .filter(|unit| refused.contains(&anywhere(unit)))
            .cloned()
            .collect()
    }

    /// Ядро оставило эти части: без снятых они не живут. Отвечает, изменился ли от этого план.
    pub fn leave(&mut self, left: &[Unit]) -> bool {
        self.turn(left, Stand::is_taken, Stand::Stays)
    }

    /// Без снятого не живёт ничего из отмеченного.
    pub fn leave_everything(&mut self) -> bool {
        let units: Vec<_> = self.rows().flat_map(|(_, row)| row.units.clone()).collect();
        self.leave(&units)
    }

    fn turn(&mut self, units: &[Unit], fits: impl Fn(Stand) -> bool, into: Stand) -> bool {
        let units: HashSet<Unit> = units.iter().map(anywhere).collect();
        let is_named =
            |row: &ChangeRow| row.units.iter().any(|unit| units.contains(&anywhere(unit)));
        let turned = self.rows().map(|(stand, row)| {
            if fits(stand) && is_named(row) {
                into
            } else {
                stand
            }
        });
        let turned: Vec<_> = turned.collect();
        let is_changed = turned != self.stands;
        self.stands = turned;
        is_changed
    }

    /// Просьба к ядру, пока примеркой. `None` — брать стало нечего.
    pub fn work(&self) -> Option<AcceptWork> {
        let taken = self.rows().filter(|(stand, _)| stand.is_taken());
        let taken = taken.flat_map(|(_, row)| row.whole());
        let taken: HashSet<&Unit> = taken.chain(&self.won).collect();
        if taken.is_empty() {
            return None;
        }
        let left = self.rows().filter(|(stand, _)| !stand.is_taken());
        let left = left.flat_map(|(_, row)| row.whole()).chain(&self.kept);
        // Новую дорожку снятого клипа берут, если на неё лёг и отмеченный.
        let left = parts(left.filter(|unit| !taken.contains(unit)));
        Some(self.asking(if left.is_empty() {
            Choice::Everything
        } else {
            Choice::Except(left)
        }))
    }

    /// Части, которые остались не по просьбе.
    pub fn staying(&self) -> Vec<Unit> {
        let rows = self.rows().filter(|(stand, _)| *stand == Stand::Stays);
        rows.flat_map(|(_, row)| row.units.clone()).collect()
    }

    fn asking(&self, choice: Choice) -> AcceptWork {
        AcceptWork {
            from: self.comparison.from,
            into: Some(self.comparison.into),
            // Берут то, на что смотрели, даже если ветка тем временем ушла вперёд.
            at: Some(self.comparison.at),
            choice,
            prevails: parts(&self.won),
            into_at: Some(self.comparison.since),
            mode: EditMode::DryRun,
            label: None,
        }
    }
}

/// Каждую часть называют один раз, кто бы её ни нёс.
fn parts<'a>(units: impl IntoIterator<Item = &'a Unit>) -> Vec<Pick> {
    let mut known = HashSet::new();
    let units = units.into_iter().filter(|unit| known.insert(*unit));
    units.map(|unit| Pick::Part(unit.clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::variants::ChangedObject;
    use protocol::{ObjectId, Place, Revision};
    use std::collections::HashMap;

    const HELPER: VariantId = VariantId(2);

    fn whole(object: ObjectId) -> Unit {
        Unit {
            object,
            place: Place::root(HELPER),
            part: None,
        }
    }

    /// Та же часть, какой её назвало бы ядро: в принимающей ветке.
    fn told(object: ObjectId) -> Unit {
        Unit {
            place: Place::root(VariantId::MAIN),
            ..whole(object)
        }
    }

    const WIND: ObjectId = ObjectId::Clip(1);
    const TRACK: ObjectId = ObjectId::Track(7);
    const FILM: ObjectId = ObjectId::Clip(2);

    /// Убран ветер, убрана его дорожка и поправлен клип, который к ним не относится.
    fn plan(stands: [Stand; 3]) -> Plan {
        let row = |object: ObjectId, empties: Vec<Unit>| ChangeRow {
            title: None,
            words: "removed".to_owned(),
            units: vec![whole(object)],
            brings: Vec::new(),
            empties,
            spot: None,
        };
        let rows = vec![
            row(WIND, vec![whole(TRACK)]),
            row(TRACK, Vec::new()),
            row(FILM, Vec::new()),
        ];
        let comparison = Comparison {
            from: HELPER,
            into: VariantId::MAIN,
            at: Revision(7),
            since: Revision(5),
            objects: vec![ChangedObject {
                key: "all".to_owned(),
                title: "All".to_owned(),
                summary: None,
                rows: rows.clone(),
                spot: None,
            }],
            disputes: Vec::new(),
            marks: HashMap::new(),
        };
        let stand_of = |row: &ChangeRow| {
            let place = rows.iter().position(|own| own == row);
            stands[place.unwrap()]
        };
        Plan::new(&Arc::new(comparison), stand_of, Vec::new(), Vec::new())
    }

    fn except(plan: &Plan) -> Vec<ObjectId> {
        let Some(Choice::Except(picks)) = plan.work().map(|work| work.choice) else {
            panic!("{:?}", plan.work());
        };
        let objects = picks.into_iter().map(|pick| match pick {
            Pick::Part(unit) => unit.object,
            Pick::Object(object) => object,
        });
        objects.collect()
    }

    #[test]
    fn what_does_not_live_without_the_refused_stays_with_it() {
        let mut plan = plan([Stand::Refused, Stand::Usual, Stand::Usual]);
        assert!(plan.insisted().is_none(), "рукой ничего не отмечено");
        assert_eq!(except(&plan), [WIND]);
        assert!(plan.leave(&[told(TRACK)]));
        assert_eq!(except(&plan), [WIND, TRACK]);
        assert_eq!(plan.staying(), [whole(TRACK)]);
        assert!(!plan.leave(&[told(TRACK)]), "второй раз план не меняется");
        assert!(plan.leave_everything());
        assert_eq!(plan.work(), None);
    }

    #[test]
    fn what_was_ticked_by_hand_drags_the_refused_along() {
        let mut plan = plan([Stand::Refused, Stand::Insisted, Stand::Usual]);
        let asked = plan.insisted().unwrap();
        assert_eq!(asked.choice, Choice::Only(vec![Pick::Part(whole(TRACK))]));
        assert_eq!(plan.drag(&[told(WIND)]), [told(WIND)]);
        assert_eq!(plan.work().unwrap().choice, Choice::Everything);
        assert!(plan.staying().is_empty());
    }

    /// Решили сохранить дорожку: последний клип на ней тоже остаётся, иначе она ушла бы сама.
    #[test]
    fn a_kept_track_keeps_its_last_clip() {
        let plan = plan([Stand::Usual, Stand::Refused, Stand::Usual]);
        assert_eq!(except(&plan), [WIND, TRACK]);
        assert_eq!(plan.staying(), [whole(WIND)]);
    }
}
