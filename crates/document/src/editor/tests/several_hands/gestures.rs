//! Жесты двоих: каждый видит только свой, а подтверждает то, что видел.
use super::{super::pairs::turn, *};
use crate::{
    editor::{Direction, SaveState, StampError},
    model::{
        keyframe::StyleParameter,
        project::{Place, Rule},
    },
};
use std::time::SystemTime;

/// 6. Номер снятого жеста не достаётся другому: запоздавшая команда застала бы под ним чужой объект.
#[test]
fn a_number_shown_by_a_cancelled_gesture_is_not_reused() {
    let mut table = table();
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    let ghost = EditorCommand::AddMarker { at: seconds(1.0) };
    table.editor.preview_by(ANN, ghost).unwrap();
    let markers = |document: &Project| -> Vec<MarkerId> {
        document
            .markers()
            .iter()
            .map(|marker| marker.id())
            .collect()
    };
    let known = markers(table.document());
    let shown = markers(table.editor.document_for(ANN));
    let ghost = *shown.iter().find(|id| !known.contains(id)).unwrap();
    assert_eq!(
        markers(table.editor.document_for(BOB)),
        known,
        "чужой пробы не видно"
    );
    table.editor.cancel_gesture_by(ANN);
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(2.0) });
    assert!(!markers(table.document()).contains(&ghost));
}

/// 6. Непрозрачность тянут, пока другой отменяет поворот: жест не возвращает его, а метка велит посмотреть ещё раз.
#[test]
fn a_gesture_follows_anothers_undo() {
    let mut table = table();
    let video = table.scene.video;
    table.edit(BOB, turn(video, StyleParameter::Rotation, 30.0));
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    // Окно могло прислать вид целиком: в нём и чужой поворот.
    let mut style = table.document().clip(video).unwrap().style().clone();
    style.opacity = 40.0;
    let drag = EditorCommand::SetClipStyle { clip: video, style };
    table.editor.preview_by(ANN, drag).unwrap();
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    assert!(table.undo(BOB).is_restored(), "чужой жест отмене не мешает");
    let refused = table.editor.commit_previewed(&by(ANN), stamp);
    let Err(StampError::Recounted(stamp)) = refused else {
        panic!("под рукой уже другое: {refused:?}");
    };
    let done = table.editor.commit_previewed(&by(ANN), stamp).unwrap();
    assert!(matches!(done, GestureOutcome::Committed(_)));
    let style = table.document().clip(video).unwrap().style();
    assert_eq!((style.opacity, style.rotation), (40.0, 0.0));
    let closed = table.editor.commit_previewed(&by(ANN), stamp);
    assert_eq!(closed, Err(StampError::Closed));
}

/// Два жеста сразу. Каждый видит только свой, и второй подтверждённый ложится поверх первого.
#[test]
fn two_hands_drag_at_once() {
    let mut table = table();
    let (title, video) = (table.scene.title, table.scene.video);
    let drags = [
        (ANN, turn(title, StyleParameter::Opacity, 40.0)),
        (BOB, turn(video, StyleParameter::Rotation, 30.0)),
    ];
    for (author, drag) in drags {
        table.editor.begin_gesture_by(author, Place::MAIN).unwrap();
        table.editor.preview_by(author, drag).unwrap();
    }
    let seen = |table: &Table, author| {
        let document = table.editor.document_for(author);
        let opacity = document.clip(title).unwrap().style().opacity;
        (opacity, document.clip(video).unwrap().style().rotation)
    };
    assert_eq!(seen(&table, ANN), (40.0, 0.0));
    assert_eq!(seen(&table, BOB), (100.0, 30.0));
    assert_eq!(*table.document(), table.scene.document);
    for author in [ANN, BOB] {
        let stamp = table.editor.gesture_stamp(author).unwrap();
        let done = table.editor.commit_previewed(&by(author), stamp).unwrap();
        assert!(matches!(done, GestureOutcome::Committed(_)));
    }
    assert_eq!(seen(&table, ANN), (40.0, 30.0));
}

/// 6. Пока один тянет, другой сохраняет: файл верен, и «не сохранено» о недотянутом не говорит.
#[test]
fn a_save_during_a_gesture_is_about_the_confirmed() {
    let mut table = table();
    let title = table.scene.title;
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    let drag = turn(title, StyleParameter::Opacity, 40.0);
    table.editor.preview_by(ANN, drag).unwrap();
    let begin = table.editor.begin_save(SaveTarget::OwnFile).unwrap();
    assert_eq!(*begin.snapshot, table.scene.document);
    assert!(
        table
            .editor
            .complete_save(begin.ticket, SystemTime::UNIX_EPOCH)
    );
    assert_eq!(table.editor.save_state(), SaveState::Saved);
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    table.editor.commit_previewed(&by(ANN), stamp).unwrap();
    assert_eq!(table.editor.save_state(), SaveState::Dirty);
}

/// Чужая правка убрала то, что тянут: жест снят, причина известна, чужое осталось.
#[test]
fn a_gesture_over_a_deleted_clip_is_lost() {
    let mut table = table();
    let title = table.scene.title;
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    let drag = turn(title, StyleParameter::Opacity, 40.0);
    table.editor.preview_by(ANN, drag.clone()).unwrap();
    table.edit(BOB, delete(title));
    assert!(table.editor.preview_by(ANN, drag).is_err());
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    let done = table.editor.commit_previewed(&by(ANN), stamp).unwrap();
    assert!(matches!(done, GestureOutcome::Lost(_)));
    assert!(table.document().clip(title).is_none());
}

/// Под рукой вещь может накрыть и чужую: она ещё в пути. Отпустить её там нельзя — документ стал бы неверным.
#[test]
fn a_gesture_does_not_leave_a_broken_document() {
    let mut table = table();
    let main = table.document().track_of_clip(table.scene.video).unwrap();
    let (track, clips) = (main.id(), main.clips());
    let (clip, start) = (clips[0].id(), clips[1].start());
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    let drag = EditorCommand::MoveClip {
        clip,
        to_track: track,
        start,
    };
    table.editor.preview_by(ANN, drag).unwrap();
    let shown = table.editor.document_for(ANN).clip(clip).unwrap();
    assert_eq!(shown.start(), start);
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    let done = table.editor.commit_previewed(&by(ANN), stamp).unwrap();
    let GestureOutcome::Lost(CommandError::Broken(breach)) = done else {
        panic!("два клипа на одном месте: {done:?}");
    };
    assert_eq!(breach.rule, Rule::SpotTaken);
    assert_eq!(*table.document(), table.scene.document);
    assert!(!table.editor.can_step(ANN, Direction::Back));
}
