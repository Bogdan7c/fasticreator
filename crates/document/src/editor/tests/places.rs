//! Правка называет место сама: в закрытый монтаж, вид и формат не входят, чтобы их поправить.
use super::compounds::{fold, length};
use super::*;
use crate::{
    editor::{CompoundEdit, EditorController, HistoryOutcome},
    model::{
        ids::CompoundId,
        knowledge::Knowledge,
        project::{FrameEdit, LookEdit, Place, PlaceGone, SequenceId},
        settings::FrameAspectPreset,
    },
};
use property::Id;

/// Сеанс, в котором видеоклип лежит внутри составного, а смотрят на главный монтаж.
fn with_a_closed_compound() -> (Viewer, Place, ClipId, ClipId) {
    let mut test = test_document();
    let clip = test.video_clip;
    let (inside, outer) = fold(&mut test.controller, vec![clip]);
    (test.controller, Place::of(inside), clip, outer)
}

fn cut_to(clip: ClipId, end: f64) -> EditorCommand {
    EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: seconds(end),
    }
}

fn faded(document: &Project, clip: ClipId, opacity: f32) -> EditorCommand {
    let mut style = document.clip(clip).unwrap().style().clone();
    style.opacity = opacity;
    EditorCommand::SetClipStyle { clip, style }
}

fn opacity_from(editor: &EditorController, place: Place, clip: ClipId) -> f32 {
    let seen = editor.document().seen_from(place, &Knowledge::default());
    seen.unwrap().clip(clip).unwrap().style().opacity
}

fn assert_nobody_stands_inside(editor: &EditorController) {
    assert_eq!(editor.confirmed_document().place(), Place::MAIN);
    assert_eq!(editor.document().place(), Place::MAIN);
}

/// Составной клип правят, не открывая: смотрящий остаётся в главном монтаже и видит только последствие снаружи.
#[test]
fn a_closed_compound_is_edited_without_entering_it() {
    let (mut viewer, inside, clip, outer) = with_a_closed_compound();
    // Из главного монтажа этого клипа не достать: место в команде и решает, где она действует.
    assert!(viewer.apply(cut_to(clip, 1.5)).is_err());
    let done = viewer.editor_mut().apply(inside, cut_to(clip, 1.5));
    assert_eq!(done.unwrap().place(), inside);
    assert_nobody_stands_inside(&viewer);
    viewer.look_again();
    assert_eq!(viewer.place(), Place::MAIN, "взгляд никуда не уходил");
    assert_eq!(length(&viewer, outer), 1.5);
    // Отмена называет место правки: куда смотреть, решает тот, кто отменял.
    let HistoryOutcome::Restored(step) = viewer.editor_mut().undo().unwrap() else {
        panic!("отменять было что")
    };
    assert_eq!(step.place(), inside);
    assert_nobody_stands_inside(&viewer);
    viewer.look_again();
    assert_eq!(viewer.place(), Place::MAIN);
    assert_eq!(length(&viewer, outer), 4.0);
}

/// Вид графики тоже правят из другого места, и остальные виды этого не замечают.
#[test]
fn a_look_and_a_format_are_edited_from_elsewhere() {
    let mut test = test_document();
    let text = test.controller.document().tracks()[2].clips()[0].id();
    let (inside, _) = fold(&mut test.controller, vec![text]);
    let SequenceId::Compound(compound) = inside else {
        panic!("внутри составного клипа")
    };
    let editor = test.controller.editor_mut();
    let add = CompoundEdit::Look {
        compound,
        edit: LookEdit::Add { like: None },
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Compound(add));
    let DocumentChange::LookAdded { look } = *added.unwrap().change() else {
        panic!("вид должен появиться")
    };
    let first = Place::of(inside);
    let second = Place {
        look: Some(look),
        ..first
    };
    let seen = editor.document().seen_from(second, &Knowledge::default());
    let command = faded(&seen.unwrap(), text, 40.0);
    editor.apply(second, command).unwrap();
    assert_eq!(opacity_from(editor, second, text), 40.0);
    assert_eq!(opacity_from(editor, first, text), 100.0);

    // Размер клипа в вертикальном кадре — свой у формата.
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Frames(add));
    let DocumentChange::FormatAdded { format } = *added.unwrap().change() else {
        panic!("формат должен появиться")
    };
    let vertical = Place {
        format: Some(format),
        ..Place::MAIN
    };
    let clip = test.video_clip;
    let turn = |document: &Project, place| {
        let seen = document.seen_from(place, &Knowledge::default());
        seen.unwrap().clip(clip).unwrap().style().rotation
    };
    let editor = test.controller.editor_mut();
    let seen = editor.document().seen_from(vertical, &Knowledge::default());
    let mut style = seen.unwrap().clip(clip).unwrap().style().clone();
    style.rotation = 30.0;
    let command = EditorCommand::SetClipStyle { clip, style };
    editor.apply(vertical, command).unwrap();
    assert_eq!(turn(editor.document(), vertical), 30.0);
    assert_eq!(turn(editor.document(), Place::MAIN), 0.0);
    assert_nobody_stands_inside(editor);
}

/// Место убрали, пока команда шла: отказ называет, чего нет, а главный монтаж вместо него никто не правит.
#[test]
fn a_command_to_a_place_that_is_gone_changes_nothing() {
    let (mut viewer, inside, clip, _) = with_a_closed_compound();
    let gone = SequenceId::Compound(CompoundId::from_value(999));
    let nameless = Id::new("format-77").unwrap();
    let places = [
        (Place::of(gone), PlaceGone::Sequence(gone)),
        (
            Place {
                look: Some(nameless),
                ..inside
            },
            PlaceGone::Look(nameless),
        ),
        (
            Place {
                format: Some(nameless),
                ..Place::MAIN
            },
            PlaceGone::Format(nameless),
        ),
    ];
    let text = viewer.document().tracks()[2].clips()[0].id();
    let before = viewer.confirmed_document().clone();
    let free = before.free_number();
    let editor = viewer.editor_mut();
    let revision = editor.revision();
    for (place, reason) in places {
        for clip in [clip, text] {
            let command = EditorCommand::Group(vec![cut_to(clip, 1.0)]);
            let refused = editor.apply(place, command);
            assert_eq!(refused, Err(CommandError::PlaceGone(reason)));
        }
        assert_eq!(before.check_place(place), Err(reason));
    }
    assert_eq!(*editor.confirmed_document(), before);
    assert_eq!(editor.confirmed_document().free_number(), free);
    assert_eq!(editor.revision(), revision);
}

/// Пока рука ведёт клип, подтверждённый документ читается прямо, а правка в другом месте ложится рядом с жестом.
#[test]
fn a_gesture_is_seen_only_by_the_hand() {
    let (mut viewer, inside, clip, outer) = with_a_closed_compound();
    let before = viewer.confirmed_document().clone();
    let undo_steps = viewer.history_size().states;
    viewer.begin_gesture().unwrap();
    let dragged = faded(viewer.document(), outer, 30.0);
    viewer.preview(dragged).unwrap();
    let shown = |editor: &EditorController| opacity_from(editor, Place::MAIN, outer);
    assert_eq!(shown(&viewer), 30.0);
    assert!(viewer.confirmed_document().is_same(&before));
    let revision = viewer.revision();

    // Команда в чужом монтаже в жест не входит: она подтверждена сразу, и Escape её не вернёт.
    viewer
        .editor_mut()
        .apply(inside, cut_to(clip, 1.5))
        .unwrap();
    assert_ne!(viewer.revision(), revision, "это настоящая правка");
    assert_eq!(shown(&viewer), 30.0, "рука держит клип по-прежнему");
    let whole = |document: &Project| document.clip(outer).unwrap().timeline().duration();
    assert_eq!(whole(viewer.confirmed_document()), seconds(1.5));
    assert_eq!(whole(viewer.editor_mut().document()), seconds(1.5));
    let revision = viewer.revision();
    let next = faded(viewer.document(), outer, 20.0);
    viewer.preview(next).unwrap();
    assert_eq!(viewer.revision(), revision, "кадр жеста — не версия");

    viewer.cancel_gesture();
    assert_eq!(shown(&viewer), 100.0);
    assert_eq!(whole(viewer.confirmed_document()), seconds(1.5));
    assert_eq!(viewer.history_size().states, undo_steps + 1);
}

/// Ходить по проекту — не править его: ни версии, ни отмены, ни повода сохраниться это не даёт.
#[test]
fn looking_around_is_not_an_edit() {
    let (mut viewer, inside, clip, _) = with_a_closed_compound();
    let (revision, states) = (viewer.revision(), viewer.history_size().states);
    let ticket = viewer.editor_mut().begin_save(SaveTarget::OwnFile).unwrap();
    let saved_at = std::time::SystemTime::UNIX_EPOCH;
    viewer.editor_mut().complete_save(ticket.ticket, saved_at);
    let before = viewer.confirmed_document().clone();
    viewer.go_to(inside).unwrap();
    assert!(viewer.document().clip(clip).is_some());
    viewer.go_to(Place::MAIN).unwrap();
    assert!(viewer.document().clip(clip).is_none());
    assert_eq!(viewer.revision(), revision);
    assert_eq!(viewer.history_size().states, states);
    assert_eq!(viewer.save_state(), SaveState::Saved);
    assert!(viewer.confirmed_document().is_same(&before));
}
