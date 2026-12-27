//! Сколько помнят, когда правок много: чужие не вытесняют своих, а забытое чужое не мешает и не теряется.
use super::{super::pairs::turn, *};
use crate::{
    editor::{Cause, HistoryLimits},
    model::keyframe::StyleParameter,
};
use std::num::NonZeroUsize;

const STATES: usize = 5;

fn short_table() -> Table {
    let limits = HistoryLimits {
        states: NonZeroUsize::new(STATES).unwrap(),
        ..HistoryLimits::default()
    };
    let scene = scene();
    let editor = EditorController::with_history(scene.document.clone(), limits);
    Table { scene, editor }
}

fn faded(clip: ClipId, opacity: f64) -> EditorCommand {
    turn(clip, StyleParameter::Opacity, opacity)
}

/// Сценарий правит без остановки, а человек сделал одну правку час назад. Его Ctrl+Z на месте, и отменяет он своё.
#[test]
fn others_do_not_push_out_my_steps() {
    for is_undone in [false, true] {
        let mut table = short_table();
        let (title, video) = (table.scene.title, table.scene.video);
        for opacity in [80.0, 60.0] {
            table
                .editor
                .apply(Place::MAIN, faded(title, opacity))
                .unwrap();
        }
        for step in 0..STATES * 6 {
            table.edit(
                BOB,
                turn(video, StyleParameter::Rotation, step as f64 + 1.0),
            );
            // Отмена и повтор — тоже версии: записи другого вытесняют и они.
            if is_undone {
                assert!(table.undo(BOB).is_restored());
            }
        }
        let rotation = table.rotation_of_video();
        for opacity in [80.0, 100.0] {
            assert!(table.editor.can_undo());
            assert!(
                table.editor.undo().unwrap().is_restored(),
                "сюда никто не писал"
            );
            assert_eq!(table.opacity(), opacity);
        }
        assert!(!table.editor.can_undo());
        assert_eq!(table.rotation_of_video(), rotation, "чужое осталось");
        assert!(table.editor.redo().unwrap().is_restored());
        assert_eq!(table.opacity(), 80.0);
    }
}

/// У каждого свои шаги, и своих не больше положенного.
#[test]
fn every_author_has_the_same_number_of_steps() {
    let mut table = short_table();
    let (title, video) = (table.scene.title, table.scene.video);
    for step in 0..STATES * 2 {
        let value = step as f64 + 1.0;
        table.edit(ANN, faded(title, value));
        table.edit(BOB, turn(video, StyleParameter::Rotation, value));
    }
    for author in [ANN, BOB] {
        let mut steps = 0;
        while table.undo(author).is_restored() {
            steps += 1;
        }
        assert_eq!(steps, STATES - 1, "{author:?}");
    }
}

/// Чужая запись забыта, но сверена с моим шагом заранее. Повторил другой свою — и спор уже о ней.
#[test]
fn a_dispute_outlives_the_version() {
    let mut table = short_table();
    let (title, video) = (table.scene.title, table.scene.video);
    table.edit(ANN, faded(title, 50.0));
    table.edit(BOB, faded(title, 70.0));
    let written = table.editor.revision();
    let blames = |table: &mut Table| {
        let HistoryOutcome::Disputed(conflict) = table.undo(ANN) else {
            panic!("писал сюда и другой");
        };
        let contested = &conflict.contested[0];
        assert_eq!(contested.cause, Cause::Written);
        let written = contested.written.clone().unwrap();
        assert_eq!(written.author, BOB);
        written.revision
    };
    assert_eq!(blames(&mut table), written);
    for step in 0..STATES * 2 {
        table.edit(
            BOB,
            turn(video, StyleParameter::Rotation, step as f64 + 1.0),
        );
    }
    assert!(
        table.editor.standpoint(ANN, written).is_none(),
        "версия забыта"
    );
    assert_eq!(blames(&mut table), written);
    table.edit(BOB, faded(title, 90.0));
    assert!(blames(&mut table) > written, "называют последнюю");
    // Новая правка Анны легла поверх всего: отменить её можно.
    table.edit(ANN, faded(title, 20.0));
    assert!(table.undo(ANN).is_restored());
    assert_eq!(table.opacity(), 90.0);
    assert!(
        table.redo(ANN).is_restored(),
        "свой повтор спорить не с кем"
    );
    assert_eq!(table.opacity(), 20.0);
}
