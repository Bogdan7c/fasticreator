//! Сохранение, когда курсор ещё стоит в поле ввода.
use super::*;
use crate::app::tests::{number_field_centers, open_number_field, text_input};
use egui::{Event, Key, Modifiers};

fn save_key() -> Vec<Event> {
    [true, false]
        .map(|pressed| Event::Key {
            key: Key::S,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::CTRL,
        })
        .to_vec()
}

/// Число набрано, Enter не нажат, сразу Ctrl+S: в файл попадает именно набранное.
#[test]
fn save_key_works_while_typing_and_keeps_the_typed_value() {
    let directory = TempDir::new("save-while-typing");
    let path = directory.path().join("typed.fcreator");
    let mut app = app_with_files(
        None,
        Some(path.clone()),
        Box::new(AtomicProjectWriter::new()),
    );
    let clip = app.document().tracks()[2].clips()[0].id();
    app.state.select_clip(clip);
    let context = Context::default();
    let first = run_frame_output(&context, &mut app, raw_input(Vec::new(), 0.0));
    let scale = number_field_centers(&first.shapes, &app.config)[0];
    open_number_field(&context, &mut app, scale, 0.1);
    let _ = run_frame(&context, &mut app, text_input("80"), 0.2);
    assert!(context.egui_wants_keyboard_input(), "курсор стоит в поле");

    let _ = run_frame(&context, &mut app, save_key(), 0.3);
    let _ = run_frame(&context, &mut app, Vec::new(), 0.4);
    wait_for_save(&mut app);

    assert_eq!(app.controller.save_state(), SaveState::Saved);
    let saved = load_document(&path).expect("проект записан");
    assert_eq!(saved.document.clip(clip).unwrap().style().scale_x(), 80.0);
}
