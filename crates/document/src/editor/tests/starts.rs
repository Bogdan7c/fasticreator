//! Начало ветки, из которого уходит одна из принятых работ: спорное остаётся за поздней, а остальное возвращается.
use super::{
    pairs::{scene, turn},
    *,
};
use crate::editor::CopiesEdit;
use crate::model::{
    copies::CopiesKnob,
    keyframe::StyleParameter,
    knowledge::Knowledge,
    media::MediaRemovalPolicy,
    project::{GapPolicy, LinkPolicy, Place, Sides},
};

const OPACITY: StyleParameter = StyleParameter::Opacity;
const TURN: StyleParameter = StyleParameter::Rotation;

fn done(document: &Project, place: Place, commands: Vec<EditorCommand>) -> Project {
    let mut controller = EditorController::new(document.clone());
    for command in commands {
        controller.apply(place, command).unwrap();
    }
    controller.confirmed_document().clone()
}

fn delete(clips: Vec<ClipId>) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips,
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

fn opacity(document: &Project, clip: ClipId) -> f32 {
    document.clip(clip).unwrap().style().opacity
}

/// Раннюю работу сняли, а поздняя стоит: о чём спорят, остаётся за ней, остальное уходит вместе с ранней.
#[test]
fn the_later_step_keeps_what_both_have_changed() {
    let it = scene();
    let first = vec![turn(it.title, OPACITY, 40.0), turn(it.title, TURN, 9.0)];
    let from = done(&it.document, Place::MAIN, first);
    let to = done(&from, Place::MAIN, vec![turn(it.title, OPACITY, 70.0)]);
    let sides = Sides {
        base: &from,
        ours: &to,
        theirs: &it.document,
    };
    let start = sides.merge_starts(&Knowledge::default());
    let style = start.clip(it.title).unwrap().style();
    let before = it.document.clip(it.title).unwrap().style();
    assert_eq!((style.opacity, style.rotation), (70.0, before.rotation));
    // Кроме спорного, ранняя ничего и не принесла: поздняя остаётся целиком.
    let from = done(
        &it.document,
        Place::MAIN,
        vec![turn(it.title, OPACITY, 40.0)],
    );
    let to = done(&from, Place::MAIN, vec![turn(it.title, OPACITY, 70.0)]);
    let sides = Sides {
        base: &from,
        ours: &to,
        theirs: &it.document,
    };
    assert_eq!(sides.merge_starts(&Knowledge::default()), to);
}

/// Ранняя работа убрала клип, а поздняя — и сам файл, из которого он сделан. Вернуть клип некуда, но возвращается всё остальное.
#[test]
fn what_stands_on_a_lost_thing_yields_alone() {
    let it = scene();
    let media = it.document.clip(it.audio).unwrap().media_source().unwrap();
    let first = vec![delete(vec![it.audio]), turn(it.title, OPACITY, 40.0)];
    let reached = done(&it.document, Place::MAIN, first);
    let gone = EditorCommand::RemoveMediaSource {
        media,
        policy: MediaRemovalPolicy::RefuseWhenInUse,
    };
    let ours = done(&reached, Place::MAIN, vec![gone]);
    let sides = Sides {
        base: &reached,
        ours: &ours,
        theirs: &it.document,
    };
    let start = sides.merge_starts(&Knowledge::default());
    assert!(start.clip(it.audio).is_none() && start.media_source(media).is_none());
    assert_eq!(opacity(&start, it.title), opacity(&it.document, it.title));
}

/// То же, когда спорного сама ранняя работа не меняла, а только стояла на нём: ручка копий, которых больше нет.
#[test]
fn a_knob_of_lost_copies_yields_alone() {
    let it = scene();
    let copies = |edit| EditorCommand::EditCopies {
        clip: it.title,
        edit,
    };
    let add = copies(CopiesEdit::Add(Box::default()));
    let reached = done(&it.document, Place::MAIN, vec![add]);
    let seed = CopiesKnob::Seed.knob().id();
    let set = copies(CopiesEdit::Values([(seed, 7.0.into())].into()));
    let back = vec![set, turn(it.video, OPACITY, 40.0)];
    let theirs = done(&reached, Place::MAIN, back);
    let gone = vec![copies(CopiesEdit::Remove)];
    let ours = done(&reached, Place::MAIN, gone);
    let sides = Sides {
        base: &reached,
        ours: &ours,
        theirs: &theirs,
    };
    let start = sides.merge_starts(&Knowledge::default());
    assert!(start.clip(it.title).unwrap().copies().is_none());
    assert_eq!(opacity(&start, it.video), 40.0);
}
