#![allow(clippy::unwrap_used)]
//! Проба показывает ровно то, что получится, и документа не касается.
use super::*;
use crate::{
    editor::EditorController,
    model::{
        ids::ClipId,
        project::{ClipOpError, ClipSpec, GapPolicy, LinkPolicy, TrackKind},
        shape::{Shape, ShapeKind},
        time::{Time, TimeRange},
    },
};

/// Две фигуры на своих дорожках.
fn two_shapes() -> (Project, [ClipId; 2]) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
    let clips = [ShapeKind::Rectangle, ShapeKind::Star].map(|kind| {
        let track = project.add_track(TrackKind::Text, "T");
        let spec = ClipSpec::shape(Shape::new(kind), range);
        project.add_clip(track, spec).unwrap()
    });
    (project, clips)
}

fn delete(clip: ClipId) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

/// Проба идёт той же дорогой, что и правка, вместе с уборкой опустевших дорожек.
#[test]
fn a_rehearsal_ends_where_the_edit_ends() {
    let (project, [first, _]) = two_shapes();
    let nothing = Knowledge::default();
    let tried = Rehearsal::of(&project, Place::MAIN, [delete(first)], &nothing);
    let mut editor = EditorController::new(project.clone());
    editor.apply(Place::MAIN, delete(first)).unwrap();
    assert_eq!(tried.document(), editor.document());
    assert_eq!(tried.document().tracks().len(), 1);
    assert_eq!(project.tracks().len(), 2, "сам документ прежний");
    assert_eq!(tried.seen(&nothing), *editor.document());
}

/// Отказ одной команды остальным не мешает, и о нём известно.
#[test]
fn a_refusal_does_not_stop_the_rest() {
    let (project, [first, second]) = two_shapes();
    let missing = ClipId::from_value(999);
    let commands = [delete(first), delete(missing), delete(second)];
    let tried = Rehearsal::of(&project, Place::MAIN, commands, &Knowledge::default());
    let expected = CommandError::Clip(ClipOpError::ClipNotFound);
    assert_eq!(tried.refused(), [expected]);
    assert_eq!(tried.document().clip_count(), 0);
}
