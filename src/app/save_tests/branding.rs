//! Совместимость после переименования проверяется через настоящий UI и фоновую запись.

use super::*;
use crate::app::tests::pointer_events;
use crate::model::fixtures::FixtureId;
use crate::test_support::fixture_project;
use egui::{Event, FullOutput, Pos2};

// Одна шкала времени на весь сценарий: историю pointer в egui нельзя откатывать назад.
fn frame(
    context: &Context,
    app: &mut EditorApp,
    seconds: &mut f64,
    events: Vec<Event>,
) -> FullOutput {
    *seconds += 0.05;
    run_frame_output(context, app, raw_input(events, *seconds))
}

fn click(context: &Context, app: &mut EditorApp, seconds: &mut f64, at: Pos2) {
    frame(context, app, seconds, pointer_events(at, true));
    frame(context, app, seconds, pointer_events(at, false));
}

fn click_file_menu(context: &Context, app: &mut EditorApp, seconds: &mut f64, item: &str) {
    let output = frame(context, app, seconds, Vec::new());
    let button = text_center(&output.shapes, "File").expect("File menu is rendered");
    click(context, app, seconds, button);
    let output = frame(context, app, seconds, Vec::new());
    let row = text_center(&output.shapes, item).expect("requested file action is rendered");
    click(context, app, seconds, row);
}

#[test]
fn old_project_opens_renders_and_saves_as_fasticreator_through_the_file_menu() {
    let directory = TempDir::new("ui-brand-migration");
    let old_path = directory.file("Legacy.fcut");
    let new_path = directory.file("Migrated.fcreator");
    let document = fixture_project(FixtureId::Vertical);
    let original = directory.file("original.fcreator");
    crate::project_file::save_document(&document, &original, &AtomicProjectWriter).unwrap();
    let mut old_file: serde_json::Value =
        serde_json::from_slice(&fs::read(original).unwrap()).unwrap();
    old_file["format"] = "fasticut-project".into();
    let old_bytes = serde_json::to_vec(&old_file).unwrap();
    fs::write(&old_path, &old_bytes).unwrap();

    let mut app = app_with_files(
        Some(old_path.clone()),
        Some(new_path.clone()),
        Box::new(AtomicProjectWriter),
    );
    let context = Context::default();
    let mut seconds = 0.0;
    click_file_menu(&context, &mut app, &mut seconds, "Open Project…");
    app.wait_for_opening();
    assert_eq!(app.document(), &document);
    let output = frame(&context, &mut app, &mut seconds, Vec::new());
    assert!(text_center(&output.shapes, "Fasticreator 0.1").is_some());
    assert!(text_center(&output.shapes, "Legacy").is_some());
    assert_eq!(app.controller.save_state(), SaveState::Saved);

    click_file_menu(&context, &mut app, &mut seconds, "Save As…");
    wait_for_save(&mut app);
    assert_eq!(load_document(&new_path).unwrap().document, document);
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(&new_path).unwrap()).unwrap();
    assert_eq!(saved["format"], "fasticreator-project");
    assert_eq!(fs::read(old_path).unwrap(), old_bytes);
    let output = frame(&context, &mut app, &mut seconds, Vec::new());
    assert!(text_center(&output.shapes, "Migrated").is_some());
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}
