//! Спор, который человек решил в пользу принимаемой работы.
//!
//! Мимо слияния решённое не пишут. Берут начало, в котором наша перемена уже есть: тогда эту часть меняет одна другая сторона,
//! спорить не с кем, и обычное слияние ставит её значение. Наше уступает только в названном. Если вместе с ним пропало бы ещё
//! что-то, спор остаётся спором.
use super::{Choice, Chosen, Pick, known_as, parts::Items};
use crate::model::{
    dispute::Unit,
    knowledge::Knowledge,
    project::{Dispute, Project, Reason, Sides},
};
use std::collections::BTreeSet;

/// Как человек решил споры и глядя на что.
#[derive(Debug, Clone)]
pub struct Verdict {
    /// Части, в которых верх берёт другая сторона: как их назвало сравнение.
    pub prevails: Vec<Pick>,
    /// Наша сторона, какой он её тогда видел. Поменяли с тех пор спорное ещё раз — о новом он не решал, и это снова спор, даже если сводить
    /// теперь можно и без него.
    pub seen: Project,
}

/// Обе работы вместе, когда часть споров решена заранее.
#[derive(Debug, Clone)]
pub struct Yielded {
    pub document: Project,
    /// Наши перемены, которые уступили.
    pub overruled: Vec<Unit>,
}

impl Sides<'_> {
    /// Сводит обе работы, а в спорах, которые решил `verdict`, верх берёт другая сторона. Споры, которых никто не решил, — перечнем.
    /// Где спора нет, решение ничего не меняет.
    pub fn merge_yielding(
        self,
        verdict: Option<&Verdict>,
        knowledge: &Knowledge,
    ) -> Result<Yielded, Vec<Dispute>> {
        let prevails = verdict.map_or(&[][..], |verdict| &verdict.prevails);
        let unseen = verdict.map(|verdict| self.unseen_by(verdict));
        if let Some(unseen) = unseen.filter(|unseen| !unseen.is_empty()) {
            return Err(unseen);
        }
        let mut yielding: BTreeSet<Unit> = BTreeSet::new();
        let mut given: Option<Chosen> = None;
        // С каждым кругом уступает что-то ещё, поэтому кругов не больше, чем перемен.
        loop {
            let sides = Sides {
                base: given.as_ref().map_or(self.base, |given| &given.document),
                ..self
            };
            let disputes = match sides.merge(knowledge) {
                Ok(document) => {
                    return Ok(Yielded {
                        document,
                        overruled: given.map(|given| given.taken).unwrap_or_default(),
                    });
                }
                Err(disputes) => disputes,
            };
            let decided = disputes.iter().filter(|one| one.is_decided_by(prevails));
            let before = yielding.len();
            yielding.extend(decided.map(|one| known_as(one.ours)));
            if yielding.len() == before {
                return Err(disputes);
            }
            let Some(next) = self.base_with_ours(&yielding, knowledge) else {
                return Err(disputes);
            };
            given = Some(next);
        }
    }

    /// Решённое, в котором наша сторона поменяла что-то уже после того, как её видели: ещё раз поставила своё, вернула как было, убрала вещь
    /// целиком или положила новое на то, что там убирают. Остальная её работа решению не мешает.
    fn unseen_by(self, verdict: &Verdict) -> Vec<Dispute> {
        let late = self.ours.claims_since(&verdict.seen);
        let theirs = self.theirs.claims_since(self.base);
        let disputed = theirs.disputed_by(&late).into_iter();
        let disputes = disputed.map(|(theirs, late)| Dispute {
            reason: Reason::SamePart,
            ours: late.unit,
            theirs: theirs.unit,
        });
        let decided = disputes.filter(|one| one.is_decided_by(&verdict.prevails));
        decided.collect()
    }

    /// Начало, в котором наши перемены `units` уже сделаны. `None` — с ними пришлось бы взять и другое, что мы сделали: слияние
    /// сочло бы его прошлым и молча потеряло. Убранное следом — другое дело: вместе с клипом ушли его эффекты и опустевшая
    /// дорожка, и вернуться они обязаны вместе с ним.
    fn base_with_ours(self, units: &BTreeSet<Unit>, knowledge: &Knowledge) -> Option<Chosen> {
        let picks = units.iter().copied().map(Pick::Part).collect();
        let choice = Choice::Only(picks);
        let chosen = self.base.choose(self.ours, &choice, knowledge).ok()?;
        let ours = Items::between(self.base, self.ours);
        let gone = ours.list.iter().filter(|item| item.is_gone());
        let gone: BTreeSet<Unit> = gone.flat_map(|item| &item.units).copied().collect();
        let mut taken = chosen.taken.iter();
        let loses_nothing =
            taken.all(|unit| units.contains(&known_as(*unit)) || gone.contains(unit));
        loses_nothing.then_some(chosen)
    }
}

impl Dispute {
    /// Решён ли этот спор заранее. Два клипа на одном месте так не решают: уступивший пропал бы целиком.
    fn is_decided_by(&self, prevails: &[Pick]) -> bool {
        let is_named = |pick: &Pick| match *pick {
            Pick::Object(object) => [self.ours.object, self.theirs.object].contains(&object),
            Pick::Part(unit) => known_as(unit) == known_as(self.theirs),
        };
        self.reason == Reason::SamePart && prevails.iter().any(is_named)
    }
}
