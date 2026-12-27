//! Составные клипы через команды: правки внутри, отмена из другого монтажа, перетаскивание.
use super::*;
use crate::editor::CompoundEdit;
use crate::model::ids::CompoundId;
use crate::model::outside::OutsideValue;
use crate::model::project::{
    LinkPolicy, Material, OutsideEdit, OutsideListEdit, PlaceGone, SequenceId,
};

const LINKS: LinkPolicy = LinkPolicy::PreserveLinks;

/// Сворачивает клипы и отдаёт монтаж внутри вместе с картинкой нового клипа.
pub(super) fn fold(controller: &mut Viewer, clips: Vec<ClipId>) -> (SequenceId, ClipId) {
    let edit = CompoundEdit::Fold {
        clips,
        links: LINKS,
        center: None,
    };
    let change = apply_ok(controller, EditorCommand::Compound(edit));
    let DocumentChange::CompoundFolded { clips, .. } = change else {
        panic!("ожидали свёрнутые клипы, пришло {change:?}")
    };
    let compound = controller.document().clip(clips[0]).unwrap().compound();
    (SequenceId::Compound(compound.unwrap()), clips[0])
}

fn set_length(controller: &mut Viewer, clip: ClipId, seconds_long: f64) {
    let command = EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: seconds(seconds_long),
    };
    apply_ok(controller, command);
}

pub(super) fn length(controller: &Viewer, clip: ClipId) -> f64 {
    let clip = controller.document().clip(clip).unwrap();
    clip.timeline().duration().as_secs_f64()
}

/// Посмотреть внутрь — не правка: файл не изменён, отменять нечего.
#[test]
fn entering_a_compound_is_not_an_edit() {
    let mut test = test_document();
    let (inside, _) = fold(&mut test.controller, vec![test.video_clip]);
    let before = test.controller.revision();
    let save = test
        .controller
        .editor_mut()
        .begin_save(SaveTarget::OwnFile)
        .unwrap();
    test.controller
        .editor_mut()
        .complete_save(save.ticket, std::time::SystemTime::UNIX_EPOCH);
    test.controller.enter_sequence(inside).unwrap();
    assert_eq!(before, test.controller.revision(), "версия только у правок");
    assert_eq!(test.controller.save_state(), SaveState::Saved);
    assert!(test.controller.document().clip(test.video_clip).is_some());
    let missing = SequenceId::Compound(CompoundId::from_value(999));
    assert_eq!(
        test.controller.enter_sequence(missing),
        Err(PlaceGone::Sequence(missing))
    );
    assert_eq!(test.controller.document().open_sequence(), inside);
}

/// Правка внутри меняет длину клипа снаружи той же записью истории, а отмена
/// возвращает туда, где правка сделана.
#[test]
fn undo_returns_to_where_the_change_was_made() {
    let mut test = test_document();
    let controller = &mut test.controller;
    let (inside, outside) = fold(controller, vec![test.video_clip]);
    controller.enter_sequence(inside).unwrap();
    set_length(controller, test.video_clip, 1.5);
    controller.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(length(controller, outside), 1.5);

    controller.undo().unwrap();
    assert_eq!(controller.document().open_sequence(), inside);
    assert_eq!(length(controller, test.video_clip), 4.0);
    controller.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(length(controller, outside), 4.0);

    controller.redo().unwrap();
    assert_eq!(controller.document().open_sequence(), inside);
    controller.enter_sequence(SequenceId::Root).unwrap();
    assert_eq!(length(controller, outside), 1.5);
}

/// Отменили само сворачивание, находясь внутри: возвращаемся в главный монтаж.
#[test]
fn undoing_the_fold_from_inside_leaves_the_compound() {
    let mut test = test_document();
    let before = test.controller.document().clone();
    let (inside, _) = fold(&mut test.controller, vec![test.video_clip]);
    test.controller.enter_sequence(inside).unwrap();
    test.controller.undo().unwrap();
    assert_eq!(test.controller.document().open_sequence(), SequenceId::Root);
    assert_eq!(*test.controller.document(), before);
    test.controller.redo().unwrap();
    assert!(test.controller.document().has_sequence(inside));
}

/// Отказ не оставляет следа: ни в документе, ни в номерах будущих клипов.
#[test]
fn a_refused_compound_command_changes_nothing() {
    let mut test = test_document();
    let original = test.controller.document().clone();
    let (inside, outside) = fold(&mut test.controller, vec![test.video_clip]);
    let SequenceId::Compound(compound) = inside else {
        panic!("внутри составного клипа")
    };
    let saved = test.controller.document().clone();
    let refused = [
        EditorCommand::Compound(CompoundEdit::Remove { compound }),
        EditorCommand::Compound(CompoundEdit::Rename {
            compound,
            name: "  ".into(),
        }),
        EditorCommand::Compound(CompoundEdit::Fold {
            clips: Vec::new(),
            links: LINKS,
            center: None,
        }),
        EditorCommand::Compound(CompoundEdit::BreakApart {
            clips: vec![test.audio_clip],
            links: LINKS,
        }),
    ];
    for command in refused {
        assert!(
            test.controller.apply(command.clone()).is_err(),
            "{command:?}"
        );
        assert_eq!(*test.controller.document(), saved);
    }
    // Сам в себя составной клип не кладётся ни напрямую, ни повторной вставкой.
    test.controller.enter_sequence(inside).unwrap();
    let place = EditorCommand::PlaceSource {
        material: Material::Compound(compound),
        edit: crate::model::project::SourceEdit::Append,
        at: Time::ZERO,
        links: LINKS,
    };
    assert_eq!(
        test.controller.apply(place).map(|_| ()),
        Err(CommandError::Clip(ClipOpError::CompoundIntoItself))
    );
    test.controller.enter_sequence(SequenceId::Root).unwrap();
    assert!(test.controller.document().clip(outside).is_some());
    // В истории по-прежнему одна запись — само сворачивание.
    test.controller.undo().unwrap();
    assert_eq!(*test.controller.document(), original);
}

/// Текст копии набирают снаружи: буквы складываются в одну отмену, а отмена спрятанной ручки
/// возвращает её вместе со значениями.
#[test]
fn words_typed_outside_are_one_undo() {
    let mut test = test_document();
    let controller = &mut test.controller;
    let title = controller.document().tracks();
    let title = title.iter().find(|track| track.id() == test.text_track);
    let title = title.unwrap().clips()[0].id();
    let (inside, copy) = fold(controller, vec![title]);
    let SequenceId::Compound(compound) = inside else {
        panic!("ожидали составной клип")
    };
    let id = controller.document().face_of(compound)[0].id;
    let words = |controller: &Viewer| {
        let clip = controller.document().clip(copy).unwrap();
        clip.outside().unwrap().words_of(id).unwrap().to_owned()
    };
    let before = words(controller);
    for typed in ["A", "An", "Anna"] {
        let edit = OutsideEdit::Put(vec![(id, OutsideValue::Words(typed.to_owned()))]);
        apply_ok(controller, EditorCommand::EditOutside { clip: copy, edit });
    }
    controller.finish_typing();
    let edit = OutsideListEdit::Hide(id);
    apply_ok(
        controller,
        EditorCommand::EditOutsideList { compound, edit },
    );
    assert!(controller.document().face_of(compound).is_empty());
    controller.undo().unwrap();
    assert_eq!(words(controller), "Anna");
    controller.undo().unwrap();
    assert_eq!(words(controller), before);
}
