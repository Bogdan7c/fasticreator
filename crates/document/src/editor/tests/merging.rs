//! Слияние двух правок, начатых от одного документа.
use super::dice::{
    Dice, random_command, random_place, reopened, rich_document_for, runs, told_apart,
};
use super::*;
use crate::{
    editor::{Basis, Prepared},
    model::{
        difference::DocumentObject,
        dispute::{Claims, Part, Unit},
        knowledge::Knowledge,
        project::{Place, Sides, Track},
    },
};
use std::collections::BTreeSet;

/// Правка над снимком, номера которой уже закреплены.
pub(crate) fn edited(base: &Project, place: Place, command: EditorCommand) -> Option<Project> {
    let prepared = Prepared::on(base, place, command, Basis::AsShown(&Knowledge::default()));
    Some(prepared.ok()?.confirm().unwrap().document)
}

/// Что правка записала. Имён дорожек нет: их программа меняет и сама.
pub(crate) fn written(claims: &Claims) -> BTreeSet<Unit> {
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
pub(crate) fn recounted(merged: &Project, sides: Sides<'_>) -> BTreeSet<Unit> {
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
    let tracks = |document: &Project, is_wanted: fn(&Track) -> bool| -> BTreeSet<_> {
        let montages = document.sequences();
        let tracks = montages.flat_map(|(sequence, montage)| {
            let tracks = montage.tracks().iter().filter(|track| is_wanted(track));
            tracks.map(move |track| (sequence, track.id()))
        });
        tracks.collect()
    };
    let has_clips = |track: &Track| !track.clips().is_empty();
    let kept = &tracks(sides.ours, has_clips) & &tracks(sides.theirs, has_clips);
    let gone = &kept - &tracks(merged, |_| true);
    for (sequence, montage) in sides.base.sequences() {
        let place = Place::of(sequence);
        let own = montage.tracks().iter();
        for track in own.filter(|track| gone.contains(&(sequence, track.id()))) {
            // Убирают только нетронутую, поэтому и эффекты на ней прежние: ушли они вместе с нею.
            let effects = track.effects().instances().iter().map(|one| one.id());
            let effects = effects.map(DocumentObject::Effect);
            let objects = effects.chain([DocumentObject::Track(track.id())]);
            units.extend(objects.map(|object| Unit::of_whole(object, place)));
        }
    }
    // Дорожка, которую один опустошил и отпустил, а другой настроил: для первого она появилась снова, вся сразу.
    for (track, tuned) in returned_tracks(merged, sides) {
        let claims = tuned.claims_since(sides.base);
        let own = claims.iter().map(|claim| claim.unit);
        units.extend(own.filter(|unit| unit.object == DocumentObject::Track(track)));
        let effects = tuned.track_anywhere(track).into_iter();
        let effects = effects.flat_map(|track| track.effects().instances());
        let objects = effects.map(|one| DocumentObject::Effect(one.id()));
        let objects = objects.chain([DocumentObject::Track(track)]);
        let montages = merged.sequences();
        let mut montages = montages.filter(|(_, montage)| {
            let mut tracks = montage.tracks().iter();
            tracks.any(|own| own.id() == track)
        });
        let place = montages
            .next()
            .map_or(Place::MAIN, |(sequence, _)| Place::of(sequence));
        units.extend(objects.map(|object| Unit::of_whole(object, place)));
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

/// Дорожки, которых у одной из сторон уже нет, а в итоге они есть, и сторона, которая их настроила.
fn returned_tracks<'a>(merged: &Project, sides: Sides<'a>) -> Vec<(TrackId, &'a Project)> {
    let montages = sides.base.sequences();
    let known = montages.flat_map(|(_, montage)| montage.tracks().iter().map(Track::id));
    let known = known.filter(|track| merged.track_anywhere(*track).is_some());
    let returned = known.filter_map(|track| {
        let has = |side: &Project| side.track_anywhere(track).is_some();
        match (has(sides.ours), has(sides.theirs)) {
            (true, false) => Some((track, sides.ours)),
            (false, true) => Some((track, sides.theirs)),
            _ => None,
        }
    });
    returned.collect()
}

/// Документ после нескольких случайных правок: спорить есть о чём.
pub(crate) fn random_base(dice: &mut Dice) -> Project {
    let mut document = rich_document_for(dice);
    for _ in 0..dice.roll(6) {
        let place = random_place(dice, &document);
        let seen = document.seen_from(place, &Knowledge::default()).unwrap();
        let command = random_command(dice, &seen);
        let done = command.and_then(|command| edited(&document, place, command));
        document = done.unwrap_or(document);
    }
    document
}

/// То же самое поменяли в основе графики. Повернули основу и вид одинаково — своего у вида больше нет, и называть нечего.
pub(crate) fn is_told_in_base(unit: &Unit, changed: &BTreeSet<Unit>) -> bool {
    let place = Place::of(unit.place.sequence);
    unit.place.look.is_some() && changed.contains(&Unit { place, ..*unit })
}

/// Две случайные правки либо спорят, либо сходятся, и тогда обе целиком на месте. Чью назвали первой, не важно.
#[test]
fn random_pairs_of_edits_meet_without_a_loss() {
    let [merged, disputed] = meet_by_twos(runs());
    assert!(merged > 50 && disputed > 3, "{merged} и {disputed}");
}

/// Случаи, на которых эта проверка уже падала. 20522: с дорожки, на которой лежал эффект, оба унесли по клипу. 53563: один
/// вывел титр из-под графики, другой её удлинил, и спор зависел от того, кого назвали первым.
#[test]
fn rare_pairs_meet_without_a_loss() {
    let [merged, _] = meet_by_twos([20_522, 53_563]);
    assert!(merged > 0);
}

/// Обе правки дошли целиком, и документ открывается таким же.
pub(crate) fn assert_nothing_is_lost(merged: &Project, sides: Sides<'_>, told: &str) {
    let Sides { base, ours, theirs } = sides;
    assert_eq!(reopened(merged).as_ref(), Ok(merged), "{told}");
    for (track, tuned) in returned_tracks(merged, sides) {
        let [own, tuned] = [merged, tuned].map(|it| it.track_anywhere(track).unwrap());
        let is_kept = own.mix() == tuned.mix()
            && own.effects() == tuned.effects()
            && [own.visible(), own.locked(), own.muted()]
                == [tuned.visible(), tuned.locked(), tuned.muted()];
        assert!(is_kept, "{told}настройка дорожки пропала");
    }
    let recounted = recounted(merged, sides);
    let both = written(&ours.claims_since(base));
    let both = &both | &written(&theirs.claims_since(base));
    for (own, beside) in [(ours, theirs), (theirs, ours)] {
        let written = |claims: &Claims| -> BTreeSet<Unit> {
            // Место считают вместе с его ключами: середину сдвинули — за ней поехал и весь путь.
            let units = written(claims).into_iter();
            let own = units.filter(|unit| !recounted.contains(unit));
            let own = own.filter(|unit| !recounted.contains(&unit.curve()));
            own.filter(|unit| !is_told_in_base(unit, &both)).collect()
        };
        let wanted = written(&own.claims_since(base));
        let found = written(&merged.claims_since(beside));
        let apart: Vec<_> = found.symmetric_difference(&wanted).collect();
        assert_eq!(apart, Vec::<&Unit>::new(), "{told}правка дошла не вся");
    }
}

/// Сколько пар сошлось и сколько спорит.
fn meet_by_twos(runs: impl IntoIterator<Item = u64>) -> [usize; 2] {
    let (mut merged_count, mut disputed) = (0, 0);
    for run in runs {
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
            assert_nothing_is_lost(&merged, sides, &told);
        }
    }
    [merged_count, disputed]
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
