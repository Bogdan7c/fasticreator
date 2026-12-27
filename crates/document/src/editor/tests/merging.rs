//! Слияние двух правок, начатых от одного документа.
use super::dice::{Dice, random_command, random_place, reopened, rich_document, runs, told_apart};
use super::*;
use crate::{
    editor::{Basis, Prepared},
    model::{
        difference::DocumentObject,
        dispute::{Claims, Part, Unit},
        knowledge::Knowledge,
        project::{Place, Sides},
    },
};
use std::collections::BTreeSet;

/// Правка над снимком, номера которой уже закреплены.
pub(super) fn edited(base: &Project, place: Place, command: EditorCommand) -> Option<Project> {
    let prepared = Prepared::on(base, place, command, Basis::AsShown(&Knowledge::default()));
    Some(prepared.ok()?.confirm().unwrap().document)
}

/// Что правка записала. Имён дорожек нет: их программа меняет и сама.
fn written(claims: &Claims) -> BTreeSet<Unit> {
    let written = claims.iter().filter(|claim| claim.hold.is_write());
    let units = written.map(|claim| claim.unit);
    let is_name = |unit: &Unit| {
        matches!(unit.object, DocumentObject::Track(_)) && unit.part == Part::Named("name")
    };
    // Кривая у вида графики или вся своя, или вся от основы: со сменой основы те же ключи называются иначе.
    let units = units.map(|unit| {
        if unit.place.look.is_some() {
            unit.curve()
        } else {
            unit
        }
    });
    // Середину титра в виде тоже держит программа: буквы другие — и точка вращения другая.
    let is_middle = |unit: &Unit| {
        let position = crate::model::knobs::POSITION.id();
        let is_moved = [Part::Named("pivot"), Part::Knob("", position)].contains(&unit.part);
        unit.place.look.is_some() && is_moved
    };
    // Отрезки строки названы и вместе с нею самой.
    let is_told = |unit: &Unit| unit.part == Part::Named("text.parts");
    units
        .filter(|unit| !is_name(unit) && !is_middle(unit) && !is_told(unit))
        .collect()
}

/// То, что следует из обеих правок сразу, и ни одна такого не записывала: дорожка, с которой каждый унёс по клипу, новая
/// длина графики вместе с местом её копий, ручки графики, которую другой тем временем обернул своей, новая середина титра.
fn recounted(merged: &Project, sides: Sides<'_>) -> BTreeSet<Unit> {
    let length = |document: &Project, id| document.compound(id).map(|one| one.length());
    let graphics = merged.compounds().iter().map(|one| one.id());
    let changed = graphics.filter(|id| {
        let [base, ours, theirs] = [sides.base, sides.ours, sides.theirs].map(|it| length(it, *id));
        length(merged, *id) != if ours == base { theirs } else { ours }
    });
    let mut units = BTreeSet::new();
    for graphic in merged.compounds().iter() {
        let outside = |document: &Project| {
            let known = document.compound(graphic.id());
            known.map(|one| one.outside().to_vec())
        };
        let [base, ours, theirs] = [sides.base, sides.ours, sides.theirs].map(outside);
        if outside(merged) != if ours == base { theirs } else { ours } {
            units.insert(Unit {
                object: DocumentObject::Compound(graphic.id()),
                place: Place::MAIN,
                part: Part::Named("outside"),
            });
        }
    }
    let tracks = |document: &Project| -> BTreeSet<_> {
        let montages = document.sequences();
        let tracks = montages.flat_map(|(sequence, montage)| {
            let tracks = montage.tracks().iter();
            tracks.map(move |track| (sequence, track.id()))
        });
        tracks.collect()
    };
    let kept = &tracks(sides.ours) & &tracks(sides.theirs);
    for (sequence, track) in &kept - &tracks(merged) {
        units.insert(Unit {
            object: DocumentObject::Track(track),
            place: Place::of(sequence),
            part: Part::Whole,
        });
    }
    for (sequence, montage) in merged.sequences() {
        let pivot = |document: &Project, id| {
            let montage = document.montage(sequence)?;
            let mut clips = montage.clips();
            let clip = clips.find(|clip| clip.id() == id)?;
            Some(clip.style().pivot)
        };
        let moved = montage.clips().filter(|clip| {
            let sides = [sides.base, sides.ours, sides.theirs];
            let [base, ours, theirs] = sides.map(|it| pivot(it, clip.id()));
            Some(clip.style().pivot) != if ours == base { theirs } else { ours }
        });
        let parts = [
            Part::Named("pivot"),
            Part::Knob("", crate::model::knobs::POSITION.id()),
        ];
        units.extend(moved.flat_map(|clip| {
            parts.map(|part| Unit {
                object: DocumentObject::Clip(clip.id()),
                place: Place::of(sequence),
                part,
            })
        }));
    }
    for graphic in changed {
        let unit = |object, place, part| Unit {
            object,
            place,
            part: Part::Named(part),
        };
        units.insert(unit(
            DocumentObject::Compound(graphic),
            Place::MAIN,
            "length",
        ));
        for (sequence, montage) in merged.sequences() {
            let copies = montage
                .clips()
                .filter(|clip| clip.compound() == Some(graphic));
            let place = Place::of(sequence);
            units.extend(copies.map(|copy| unit(DocumentObject::Clip(copy.id()), place, "place")));
        }
    }
    units
}

/// Документ после нескольких случайных правок: спорить есть о чём.
fn random_base(dice: &mut Dice) -> Project {
    let mut document = rich_document();
    for _ in 0..dice.roll(6) {
        let place = random_place(dice, &document);
        let seen = document.seen_from(place, &Knowledge::default()).unwrap();
        let command = random_command(dice, &seen);
        let done = command.and_then(|command| edited(&document, place, command));
        document = done.unwrap_or(document);
    }
    document
}

/// Две случайные правки либо спорят, либо сходятся, и тогда обе целиком на месте. Чью назвали первой, не важно.
#[test]
fn random_pairs_of_edits_meet_without_a_loss() {
    let (mut merged_count, mut disputed) = (0, 0);
    for run in runs() {
        let mut dice = Dice::new(run + 50_000);
        let base = random_base(&mut dice);
        for step in 0..40 {
            let mut side = || {
                let place = random_place(&mut dice, &base);
                let seen = base.seen_from(place, &Knowledge::default()).unwrap();
                let command = random_command(&mut dice, &seen)?;
                let told = format!("{place:?} {command:?}");
                Some((edited(&base, place, command)?, told))
            };
            let (Some((ours, one)), Some((theirs, other))) = (side(), side()) else {
                continue;
            };
            let told = format!("прогон {run}, шаг {step}\n{one}\n{other}\n");
            let sides = Sides {
                base: &base,
                ours: &ours,
                theirs: &theirs,
            };
            let knowledge = Knowledge::default();
            let (merged, swapped) = (sides.merge(&knowledge), sides.swapped().merge(&knowledge));
            let merged = match (merged, swapped) {
                (Ok(merged), Ok(swapped)) => {
                    let same = merged == swapped;
                    assert!(
                        same,
                        "{told}стороны неравны: {}",
                        told_apart(&merged, &swapped)
                    );
                    merged
                }
                (Err(_), Err(_)) => {
                    disputed += 1;
                    continue;
                }
                (merged, swapped) => panic!("{told}{:?} {:?}", merged.err(), swapped.err()),
            };
            merged_count += 1;
            assert_eq!(merged.breaches(), base.breaches(), "{told}");
            assert_eq!(reopened(&merged).as_ref(), Ok(&merged), "{told}");
            for (start, own, [from, to]) in [
                (&base, &ours, [&theirs, &merged]),
                (&base, &theirs, [&ours, &merged]),
            ] {
                let recounted = recounted(&merged, sides);
                // Основу и вид повернули одинаково: своего у вида больше нет, и называть нечего.
                let both = written(&ours.claims_since(&base));
                let both = &both | &written(&theirs.claims_since(&base));
                let is_told_in_base = |unit: &Unit| {
                    let place = Place::of(unit.place.sequence);
                    unit.place.look.is_some() && both.contains(&Unit { place, ..*unit })
                };
                let written = |claims: &Claims| -> BTreeSet<Unit> {
                    let units = &written(claims) - &recounted;
                    let units = units.into_iter();
                    units.filter(|unit| !is_told_in_base(unit)).collect()
                };
                let wanted = written(&own.claims_since(start));
                let found = written(&to.claims_since(from));
                assert_eq!(found, wanted, "{told}правка дошла не вся");
            }
        }
    }
    assert!(
        merged_count > 50 && disputed > 3,
        "{merged_count} и {disputed}"
    );
}

/// Правки, которые меняют сам клип и ничего не создают: их итог можно сверить с теми же правками подряд.
const fn is_about_one_clip(command: &EditorCommand) -> bool {
    matches!(
        command,
        EditorCommand::TrimClip { .. }
            | EditorCommand::TrimClipsTo { .. }
            | EditorCommand::SetClipSpeeds { .. }
            | EditorCommand::SetClipKeyframe { .. }
            | EditorCommand::DeleteClipKeyframe { .. }
            | EditorCommand::MoveClipKeyframes { .. }
            | EditorCommand::SetClipPathPoint { .. }
            | EditorCommand::SetClipPlaceAxes { .. }
            | EditorCommand::EditClipStyle { .. }
            | EditorCommand::SetClipFades { .. }
    )
}

/// Сошедшееся — то же, что те же правки одна за другой, хотя бы в одном порядке. Иначе ни одна из них не потеряна, а смысл
/// уже другой: ключ стоит на прежнем числе, но на чужом кадре.
#[test]
fn a_merge_is_the_same_as_one_after_another() {
    let mut compared = 0;
    for run in runs() {
        let mut dice = Dice::new(run + 150_000);
        let base = random_base(&mut dice);
        for step in 0..60 {
            let mut side = || {
                let place = random_place(&mut dice, &base);
                let seen = base.seen_from(place, &Knowledge::default()).unwrap();
                let command = random_command(&mut dice, &seen).filter(is_about_one_clip)?;
                Some((edited(&base, place, command.clone())?, (place, command)))
            };
            let (Some((ours, one)), Some((theirs, other))) = (side(), side()) else {
                continue;
            };
            let sides = Sides {
                base: &base,
                ours: &ours,
                theirs: &theirs,
            };
            let Ok(merged) = sides.merge(&Knowledge::default()) else {
                continue;
            };
            compared += 1;
            let told = format!("прогон {run}, шаг {step}\n{one:?}\n{other:?}");
            let differs = |document: Option<Project>| {
                let units = document.map(|document| written(&merged.claims_since(&document)));
                units.is_none_or(|units| !units.is_empty())
            };
            let [(one_place, one), (other_place, other)] = [one, other];
            let is_other_order = differs(edited(&ours, other_place, other));
            let is_other = is_other_order && differs(edited(&theirs, one_place, one));
            assert!(!is_other, "{told}");
        }
    }
    assert!(compared > 20, "сверили всего {compared}");
}
