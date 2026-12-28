//! Начало ветки бывает старше общего: часть работы приняли, а оно её потеряло. Тогда у обеих сторон лежит объект, которого
//! начало не знает, и общим он не становится, пока стороны в нём расходятся.
use super::{Sides, Whose, choice::known_as};
use crate::{
    editor::tests::{
        choosing::random_work,
        dice::{Dice, runs},
        merging::random_base,
    },
    model::{
        difference::DocumentObject,
        dispute::{Part, Unit},
        knowledge::Knowledge,
        project::{Project, SequenceId},
    },
};
use std::collections::BTreeSet;

/// Перемены вместе с тем, внутри чего каждая лежит.
fn changes(now: &Project, was: &Project) -> Vec<(Unit, Vec<DocumentObject>)> {
    let written = now.written_since(was).into_iter();
    let written = written.flat_map(crate::model::dispute::Written::one_by_one);
    let changes = written.flat_map(|one| {
        let mut inside = one.holders.clone();
        inside.push(one.object);
        if let SequenceId::Compound(graphic) = one.place.sequence {
            inside.push(DocumentObject::Compound(graphic));
        }
        let units = one
            .claims()
            .into_iter()
            .filter(|claim| claim.hold.is_write());
        let units: Vec<Unit> = units.map(|claim| claim.unit).collect();
        units.into_iter().map(move |unit| (unit, inside.clone()))
    });
    changes.collect()
}

/// Обе стороны выросли из одного и того же места, а сравнивают их от более раннего. Всё, что ветка сделала после развилки и чего
/// нет у главной, сравнение предлагает взять: само, вместе с объектом, в котором оно лежит, или спором.
#[test]
fn random_work_the_base_does_not_know_of_is_still_told() {
    let checked = compare_at_random(runs());
    assert!(checked > 100, "{checked}");
}

/// Редкие случаи, на которых эта проверка уже падала. 2584: общими сочли копии клипа, а в них у одной стороны лежала своя зона.
/// 4948: оба впервые поставили ручке ключи, каждый свой, и общей сочли кривую.
#[test]
fn rare_work_the_base_does_not_know_of_is_still_told() {
    assert!(compare_at_random([2584, 4948]) > 0);
}

/// Сколько перемен нашли на своих местах.
fn compare_at_random(runs: impl IntoIterator<Item = u64>) -> usize {
    let nothing = Knowledge::default();
    let mut checked = 0;
    for run in runs {
        let mut dice = Dice::new(run + 1_800_000);
        let base = random_base(&mut dice);
        for step in 0..12 {
            let (fork, first) = random_work(&mut dice, &base, 3);
            let (ours, one) = random_work(&mut dice, &fork, 2);
            let (theirs, other) = random_work(&mut dice, &fork, 2);
            let told =
                format!("прогон {run}, шаг {step}\nобщее\n{first}рукой\n{one}в ветке\n{other}");
            let sides = Sides {
                base: &base,
                ours: &ours,
                theirs: &theirs,
            };
            let found = sides.differences(&nothing);
            let open = found
                .iter()
                .filter(|one| matches!(one.whose, Whose::Theirs | Whose::Disputed));
            let open: BTreeSet<Unit> = open.map(|one| one.unit).collect();
            let apart: BTreeSet<Unit> = changes(&theirs, &ours)
                .into_iter()
                .map(|(unit, _)| known_as(unit))
                .collect();
            // Убрала ветка то, чего начало не знает, — видно это только со стороны главной, вместе со всем, что из этого следует:
            // длиной графики, местом её копий.
            let is_unknown = |(unit, _): &(Unit, Vec<DocumentObject>)| unit.part == Part::Whole;
            let [made, gone] = [changes(&fork, &base), changes(&theirs, &fork)]
                .map(|own| own.into_iter().filter(is_unknown).map(|own| own.0.object));
            let made: BTreeSet<DocumentObject> = made.collect();
            let left: BTreeSet<DocumentObject> = changes(&theirs, &base)
                .into_iter()
                .map(|own| own.0.object)
                .collect();
            if gone
                .into_iter()
                .any(|object| made.contains(&object) && !left.contains(&object))
            {
                continue;
            }
            let since_base = changes(&theirs, &base).into_iter();
            let since_base: BTreeSet<Unit> = since_base.map(|(unit, _)| known_as(unit)).collect();
            for (unit, inside) in changes(&theirs, &fork) {
                // Дорожка, с которой унесли последний клип, уходит сама: спрашивать не о чем, о клипе уже сказано.
                let is_track_gone = match unit.object {
                    DocumentObject::Track(track) => theirs.track_anywhere(track).is_none(),
                    _ => false,
                };
                // А что ветка вернула таким, каким оно было в начале, выглядит сделанным рукой: узнать об этом больше неоткуда.
                let is_as_in_base = !since_base.contains(&known_as(unit));
                if !apart.contains(&known_as(unit)) || is_track_gone || is_as_in_base {
                    continue;
                }
                let is_told = open.contains(&known_as(unit))
                    || open.iter().any(|own| {
                        let is_whole = own.part == Part::Whole || own.object == unit.object;
                        is_whole && inside.contains(&own.object)
                    });
                assert!(is_told, "{told}{unit:?} пропало из {found:#?}");
                checked += 1;
            }
        }
    }
    checked
}
