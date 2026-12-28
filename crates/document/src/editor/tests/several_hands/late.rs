//! Опоздавшее: дело прежнего документа в новом и жест, рядом с которым правил другой.
use super::{super::pairs::turn, *};
use crate::{
    editor::{Chore, GestureDraft, HistoryLimits, Opening},
    model::keyframe::StyleParameter,
};
use std::num::NonZeroUsize;

fn faded(clip: ClipId, opacity: f64) -> EditorCommand {
    turn(clip, StyleParameter::Opacity, opacity)
}

/// Дела взяли у одного документа, а принесли, когда открыт уже другой и в нём успели поработать. Номера записей, версий и жестов
/// в нём те же самые, но отмена, прошлые версии и жест остаются нетронутыми, какое бы дело ни опоздало.
#[test]
fn a_chore_of_the_former_document_finds_no_namesake() {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(2).unwrap(),
        ..HistoryLimits::default()
    };
    let scene = scene();
    let (title, video) = (scene.title, scene.video);
    // Один и тот же путь до середины: сколько дел сделано раньше, чем одно опоздало.
    let prepared = |done: usize| {
        let mut editor = EditorController::with_history(scene.document.clone(), limits);
        editor.begin_sharing();
        editor.begin_gesture_by(BOB, Place::MAIN).unwrap();
        let release = |editor: &mut EditorController, value| {
            let stand = editor.standpoint(ANN, editor.revision()).unwrap();
            let ready = stand.prepare(Place::MAIN, &[], |batch| {
                batch.take(faded(title, value)).map(drop)
            });
            editor.release(ready.unwrap().0, &by(ANN)).unwrap();
        };
        for value in [10.0, 20.0, 30.0] {
            release(&mut editor, value);
        }
        for _ in 0..done {
            let chore = editor.next_chore()?;
            editor.accept(chore.work());
        }
        editor.next_chore().map(|chore| (editor, chore))
    };
    let mut late = 0;
    while let Some((mut editor, chore)) = prepared(late) {
        let about = chore.subject();
        assert!(editor.still_has(about));
        let next = Opening::of(scene.document.clone(), DocumentOrigin::New, None);
        drop(editor.open(next));
        editor.begin_sharing();
        editor
            .apply_by(&by(ANN), Place::MAIN, faded(video, 50.0))
            .unwrap();
        editor.begin_gesture_by(BOB, Place::MAIN).unwrap();
        editor.preview_by(BOB, faded(title, 60.0)).unwrap();
        let seen = (
            editor.document_for(BOB).clone(),
            editor.gesture_stamp(BOB),
            editor.oldest_revision(),
            editor.save_state(),
        );
        assert!(!editor.still_has(about), "дело {late}");
        editor.accept(chore.work());
        let now = (
            editor.document_for(BOB).clone(),
            editor.gesture_stamp(BOB),
            editor.oldest_revision(),
            editor.save_state(),
        );
        assert_eq!(now, seen, "дело {late}");
        assert!(
            editor.undo_by(&by(ANN)).unwrap().is_restored(),
            "дело {late}"
        );
        assert_eq!(*editor.confirmed_document(), scene.document);
        late += 1;
    }
    assert!(late >= 3, "дел было всего {late}");
}

/// Дело о жесте, который тем временем кончился: у нового жеста того же автора другой номер.
#[test]
fn a_chore_knows_its_own_gesture() {
    let mut table = table();
    let title = table.scene.title;
    table.editor.begin_sharing();
    let gesture_chore = |table: &Table| -> Chore {
        let chore = table.editor.next_chore().unwrap();
        assert_eq!(chore.subject().gesture_of(), Some(ANN));
        chore
    };
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    table.editor.preview_by(ANN, faded(title, 40.0)).unwrap();
    let stand = table.editor.standpoint(BOB, table.editor.revision());
    let ready = stand.unwrap().prepare(Place::MAIN, &[], |batch| {
        batch.take(faded(title, 70.0)).map(drop)
    });
    table.editor.release(ready.unwrap().0, &by(BOB)).unwrap();
    let about = gesture_chore(&table).subject();
    assert!(table.editor.still_has(about));
    table.editor.cancel_gesture_by(ANN);
    assert!(!table.editor.still_has(about));
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    assert!(!table.editor.still_has(about));
}

/// Рядом с жестом правят. Пока его объектов никто не трогал, под рукой то, что автор видел, и переспрашивать его незачем. Тронули
/// их — под рукой другое, даже если всё вернули.
#[test]
fn a_neighbours_edit_is_not_a_change_in_hand() {
    let mut table = table();
    let (title, video) = (table.scene.title, table.scene.video);
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    table.editor.preview_by(ANN, faded(title, 40.0)).unwrap();
    let draft = |table: &Table| -> GestureDraft { table.editor.gesture_draft(ANN).unwrap() };
    let seen = draft(&table).seen();
    let is_as_seen = |table: &Table| draft(table).is_as_seen(&seen, &table.editor.records());
    assert!(is_as_seen(&table));
    let stamp = draft(&table).stamp();

    table.edit(BOB, faded(video, 70.0));
    table.edit(BOB, EditorCommand::AddMarker { at: seconds(1.0) });
    assert_ne!(
        table.editor.gesture_stamp(ANN),
        Some(stamp),
        "жест переложен"
    );
    assert!(is_as_seen(&table), "правили рядом");
    // Своя новая проба — уже другое.
    let mut moved = draft(&table);
    moved
        .show(|batch| batch.take(faded(title, 41.0)).map(drop))
        .unwrap();
    assert!(!moved.is_as_seen(&seen, &table.editor.records()));

    let turned = turn(title, StyleParameter::Rotation, 5.0);
    table.edit(BOB, turned);
    assert!(!is_as_seen(&table), "повернули то, что под рукой");
    assert!(table.undo(BOB).is_restored());
    assert!(!is_as_seen(&table), "вернули, но трогали");
}

/// Записей о том, кто что писал, больше нет: сказать, что под рукой всё прежнее, уже нельзя.
#[test]
fn a_forgotten_past_does_not_vouch_for_the_hand() {
    let mut table = table();
    let limits = HistoryLimits {
        states: NonZeroUsize::new(2).unwrap(),
        ..HistoryLimits::default()
    };
    table.editor = EditorController::with_history(table.scene.document.clone(), limits);
    let (title, video) = (table.scene.title, table.scene.video);
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    table.editor.preview_by(ANN, faded(title, 40.0)).unwrap();
    let seen = table.editor.gesture_draft(ANN).unwrap().seen();
    for step in 1..=4 {
        table.edit(BOB, faded(video, f64::from(step)));
    }
    let draft = table.editor.gesture_draft(ANN).unwrap();
    assert!(!draft.is_as_seen(&seen, &table.editor.records()));
}
