//! Автосохранение не ждёт, пока человек отпустит мышь, но и пойманное на полпути в файл не пишет.
use super::*;
use egui::{Event, Modifiers, PointerButton, Pos2};

/// Клип утащили, автосохранение сработало посреди движения, клип вернули на место. В файле всё это
/// время лежит подтверждённое, и после возврата несохранённых правок нет.
#[test]
fn autosave_under_a_moving_hand_writes_only_what_is_settled() {
    let directory = TempDir::new("autosave-mid-gesture");
    let path = directory.file("project.fcreator");
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save, 0.0);
    wait_for_save(&mut app);
    app.apply_file_choice(FileMenuChoice::ToggleAutosave, 100.0);
    // Эта правка закончена и ждёт своего автосохранения.
    edit_document(&mut app, 2.0);
    let settled = app.document().clone();

    let context = Context::default();
    // Кнопка мыши нажата, поэтому окно не считает жест брошенным.
    let hand = Event::PointerButton {
        pos: Pos2::new(2.0, 2.0),
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    };
    let _ = run_frame(&context, &mut app, vec![hand], 110.0);
    let clip = settled.tracks()[2].clips()[0].clone();
    let put = |app: &mut EditorApp, x: f32| {
        let mut style = clip.style().clone();
        style.pos_x = x;
        let clip = clip.id();
        app.apply_actions(vec![EditorAction::Command(EditorCommand::SetClipStyle {
            clip,
            style,
        })]);
    };
    app.apply_actions(vec![EditorAction::BeginGesture]);
    put(&mut app, clip.style().pos_x + 300.0);
    // Срок автосохранения вышел, пока рука ещё держит клип.
    let _ = run_frame(&context, &mut app, Vec::new(), 131.0);
    app.save_flow().time_is_up();
    assert!(app.controller.gesture_active());
    wait_for_save(&mut app);
    let in_file = || load_document(&path).unwrap().document;
    assert_eq!(in_file(), settled, "законченное записано, движение — нет");
    // На экране сейчас не то, что в файле, и окно этого не скрывает.
    assert_eq!(app.controller.save_state(), SaveState::Dirty);

    put(&mut app, clip.style().pos_x);
    app.apply_actions(vec![EditorAction::CommitGesture]);
    assert_eq!(app.controller.save_state(), SaveState::Saved);

    // А движение, которое закончили, следующий срок записывает.
    app.apply_actions(vec![EditorAction::BeginGesture]);
    put(&mut app, clip.style().pos_x + 300.0);
    app.apply_actions(vec![EditorAction::CommitGesture]);
    app.save_flow().time_is_up();
    wait_for_save(&mut app);
    assert_eq!(in_file(), *app.document());
}
