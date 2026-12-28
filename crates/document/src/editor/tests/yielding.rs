//! Спор решён в пользу ветки: уступает названное и ничего сверх него, а отмена возвращает сделанное рукой.
use super::{
    accepting::{ANN, Two, is_counted, opacity},
    choosing::random_work,
    dice::{Dice, clips_where, reopened, runs},
    merging::{is_told_in_base, random_base, recounted, written},
    music::{note, place as play},
    pairs::turn,
    *,
};
use crate::{
    editor::{NotAccepted, Signature},
    model::{
        difference::DocumentObject,
        dispute::Unit,
        ids::ClipId,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        performance::Repeats,
        project::{
            Choice, Clip, Dispute, GapPolicy, LinkPolicy, NewPlay, Pick, Place, Reason, SequenceId,
            Sides,
        },
    },
};
use std::collections::BTreeSet;

const OPACITY: StyleParameter = StyleParameter::Opacity;
const TURN: StyleParameter = StyleParameter::Rotation;

fn delete(clip: ClipId) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

fn every_clip(document: &Project) -> impl Iterator<Item = ClipId> {
    document.sequences().flat_map(|(_, montage)| {
        let clips = montage.clips().map(Clip::id);
        clips.collect::<Vec<_>>()
    })
}

/// Споры в том виде, в каком их показывает сравнение.
fn disputes(two: &Two) -> Vec<Dispute> {
    let sides = Sides {
        base: &two.base,
        ours: two.document(),
        theirs: two.branch.confirmed_document(),
    };
    let found = sides.differences(&Knowledge::default()).into_iter();
    found.filter_map(|one| one.dispute).collect()
}

fn named(disputes: &[Dispute]) -> Vec<Pick> {
    disputes.iter().map(|one| Pick::Part(one.theirs)).collect()
}

/// Взяли их значение, остальное рукой сделанное цело. Начало сдвинулось верно: следующая правка руки уже не спор.
#[test]
fn a_decided_dispute_takes_the_branch_and_nothing_else() {
    let (mut two, it) = Two::scene();
    two.main(turn(it.title, OPACITY, 40.0));
    two.main(turn(it.title, TURN, 8.0));
    two.main(turn(it.video, OPACITY, 30.0));
    two.branch(turn(it.title, OPACITY, 70.0));
    two.branch(turn(it.other_title, TURN, 15.0));
    let decided = named(&disputes(&two));
    let accepted = two.prepare_deciding(Choice::Everything, decided).unwrap();
    assert_eq!(accepted.overruled.len(), 1);
    assert_eq!(accepted.overruled[0].object, DocumentObject::Clip(it.title));
    two.release(&accepted);
    let turned = |document: &Project, clip| document.clip(clip).unwrap().style().rotation;
    assert_eq!(opacity(two.document(), it.title), 70.0);
    assert_eq!(turned(two.document(), it.title), 8.0);
    assert_eq!(opacity(two.document(), it.video), 30.0);
    assert_eq!(turned(two.document(), it.other_title), 15.0);
    // Передумал — своё вернулось, вместе с ним ушло и принятое.
    two.main.undo_by(&Signature::of(ANN)).unwrap();
    assert_eq!(opacity(two.document(), it.title), 40.0);
    two.main.redo_by(&Signature::of(ANN)).unwrap();
    two.main(turn(it.title, OPACITY, 90.0));
    assert_eq!(disputes(&two), []);
}

/// Решён один спор из двух: второй остаётся, и документ прежний.
#[test]
fn an_undecided_dispute_still_holds_the_work() {
    let (mut two, it) = Two::scene();
    for (clip, own, theirs) in [(it.title, 40.0, 70.0), (it.video, 30.0, 60.0)] {
        two.main(turn(clip, OPACITY, own));
        two.branch(turn(clip, OPACITY, theirs));
    }
    let title = Pick::Object(DocumentObject::Clip(it.title));
    let held = two.prepare_deciding(Choice::Everything, vec![title]);
    let Err(NotAccepted::Conflict(conflict)) = held else {
        panic!("ждали спора: {held:?}");
    };
    let left: Vec<_> = conflict.contested.iter().collect();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].proposed.object, DocumentObject::Clip(it.video));
    // Ничего не решали — не уступает и рука.
    let held = two.prepare(Choice::Everything);
    assert!(matches!(held, Err(NotAccepted::Conflict(_))));
}

/// Рука убрала клип, а ветка его правила: решили в пользу ветки — клип вернулся с её правкой. И наоборот: убран.
#[test]
fn a_removed_clip_follows_the_decision() {
    for is_removed_by_hand in [true, false] {
        let (mut two, it) = Two::scene();
        if is_removed_by_hand {
            two.main(delete(it.title));
            two.branch(turn(it.title, OPACITY, 70.0));
        } else {
            two.main(turn(it.title, OPACITY, 70.0));
            two.branch(delete(it.title));
        }
        let decided = vec![Pick::Object(DocumentObject::Clip(it.title))];
        let accepted = two.prepare_deciding(Choice::Everything, decided).unwrap();
        two.release(&accepted);
        if is_removed_by_hand {
            assert_eq!(opacity(two.document(), it.title), 70.0);
        } else {
            assert!(two.document().clip(it.title).is_none());
        }
        assert_eq!(disputes(&two), []);
    }
}

/// Рука завела в графике звук и увезла его половину в другую графику. Решённый спор о титре этого не касается: второй такой же
/// половины не появляется, и звук не двоится.
#[test]
fn a_decided_dispute_does_not_double_a_sound() {
    let document = super::dice::rich_document();
    let copy = clips_where(&document, |clip| clip.compound().is_some())[0];
    let titles = clips_where(&document, |clip| clip.text_presentation().is_some());
    let compound = document.clip(copy).unwrap().compound().unwrap();
    let mut two = Two::from(document);
    let span = two.document().clip(copy).unwrap().timeline();
    let sound = play(
        "bell",
        span,
        NewPlay::Notes {
            notes: vec![note(0, 60.0)],
            length: None,
            repeats: Repeats::Once,
        },
    );
    let inside = Place::of(SequenceId::Compound(compound));
    two.main.apply(inside, sound).unwrap();
    let half = clips_where(two.document(), |clip| {
        clip.compound().is_some() && clip.id() != copy
    });
    two.main(EditorCommand::Compound(CompoundEdit::Fold {
        clips: half,
        links: LinkPolicy::IgnoreLinks,
        center: None,
    }));
    two.main(turn(titles[0], OPACITY, 40.0));
    two.branch(turn(titles[0], OPACITY, 70.0));
    let mut known: BTreeSet<ClipId> = every_clip(two.document()).collect();
    known.extend(every_clip(two.branch.confirmed_document()));
    let decided = named(&disputes(&two));
    assert_eq!(decided.len(), 1);
    let accepted = two.prepare_deciding(Choice::Everything, decided).unwrap();
    let merged = accepted.ready.document();
    assert_eq!(opacity(merged, titles[0]), 70.0);
    let made: Vec<_> = every_clip(merged)
        .filter(|clip| !known.contains(clip))
        .collect();
    assert_eq!(made, []);
}

/// Решили в пользу ветки всё, о чём спорили. Вышло — в документе её работа целиком, а из сделанного рукой пропало только
/// уступившее, и ответ это назвал. Не вышло — спор назван, и не пропало ничего.
#[test]
fn random_decisions_lose_only_what_they_name() {
    let [met, held] = decide_at_random(runs());
    assert!(met > 0 && held > 0, "решено {met}, осталось спором {held}");
}

/// Редкие случаи, на которых эта проверка уже падала. 1056: копии графики завели вторую звуковую половину. 3072: дорожка,
/// опустошённая рукой, вернулась под клип из ветки. 11809: кривая у вида графики уступает целиком. 23062: клип выключили и в
/// основе графики, и в её виде, и своего у вида не осталось.
#[test]
fn rare_decisions_lose_only_what_they_name() {
    let [met, _] = decide_at_random([1056, 3072, 11_809, 23_062]);
    assert!(met > 0);
}

/// Сколько работ сошлось после решения и сколько всё равно спорит.
fn decide_at_random(runs: impl IntoIterator<Item = u64>) -> [usize; 2] {
    let (mut met, mut held) = (0, 0);
    for run in runs {
        let mut dice = Dice::new(run + 900_000);
        let document = random_base(&mut dice);
        for step in 0..30 {
            let mut two = Two::from(document.clone());
            let (ours, one) = random_work(&mut dice, &two.base, 3);
            let (theirs, other) = random_work(&mut dice, &two.base, 3);
            two.main = EditorController::new(ours.clone());
            two.branch = EditorController::new(theirs.clone());
            let disputes = disputes(&two);
            if disputes.is_empty() {
                continue;
            }
            let told = format!("прогон {run}, шаг {step}\nрукой\n{one}\nв ветке\n{other}");
            let accepted = match two.prepare_deciding(Choice::Everything, named(&disputes)) {
                Ok(accepted) => accepted,
                Err(NotAccepted::Conflict(_)) => {
                    held += 1;
                    continue;
                }
                Err(error) => panic!("{told}{error:?}"),
            };
            assert!(disputes.iter().all(|one| one.reason == Reason::SamePart));
            met += 1;
            let merged = accepted.ready.document();
            assert_eq!(merged.breaches_since(&ours), [], "{told}");
            assert_eq!(reopened(merged).as_ref(), Ok(merged), "{told}");
            // Своё, о чём не спорили, на месте: от документа руки итог в этих частях не отличается.
            let own: BTreeSet<Unit> = written(&ours.claims_since(&two.base));
            let theirs_document = theirs;
            let theirs = written(&theirs_document.claims_since(&two.base));
            let changed = written(&merged.claims_since(&ours));
            // Кривая у вида графики или вся своя, или вся от основы: ключ в ней назвали — назвали и её.
            let curve = |unit: &Unit| {
                let is_look = unit.place.look.is_some();
                if is_look { unit.curve() } else { *unit }
            };
            let overruled: BTreeSet<Unit> = accepted.overruled.iter().map(curve).collect();
            // Дорожка, которую рука опустошила и тем убрала, возвращается под клип из ветки.
            let is_restored = |unit: &Unit| {
                let tracks = |project: &Project, track| {
                    let mut montages = project.sequences();
                    montages
                        .any(|(_, montage)| montage.tracks().iter().any(|own| own.id() == track))
                };
                matches!(unit.object, DocumentObject::Track(track)
                    if !tracks(&ours, track) && tracks(merged, track))
            };
            // Ручки графики, которую другой тем временем обернул своей, считают по ней заново: списка такого не писал никто.
            let sides = Sides {
                base: &two.base,
                ours: &ours,
                theirs: &theirs_document,
            };
            let recounted = recounted(merged, sides);
            let lost: Vec<_> = changed
                .iter()
                .filter(|unit| own.contains(unit) && !theirs.contains(unit))
                .filter(|unit| !overruled.contains(unit))
                .filter(|unit| !is_counted(unit) && !is_restored(unit))
                .filter(|unit| !recounted.contains(unit))
                .filter(|unit| !is_told_in_base(unit, &theirs))
                .collect();
            assert_eq!(lost, Vec::<&Unit>::new(), "{told}");
        }
    }
    [met, held]
}
