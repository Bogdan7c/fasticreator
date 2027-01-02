//! Качество просмотра: выбор окна, который проект помнит, но правкой не считает.
use super::*;
use crate::model::window_view::{PreviewQuality, WindowView};
use crate::ui::preview::PreviewAction;

fn draw_in(app: &mut EditorApp, quality: PreviewQuality) {
    let action = PreviewAction::SetPreviewQuality(quality);
    app.apply_preview_actions(vec![action], &Context::default());
}

fn in_file(path: &std::path::Path) -> WindowView {
    load_document(path).unwrap().view
}

/// Черновик включили: проект не изменился, отменять нечего, а после сохранения и открытия он на месте.
#[test]
fn preview_quality_is_kept_by_the_file_and_is_not_an_edit() {
    let directory = TempDir::new("kept-preview-quality");
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(Some(path.clone()), Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(in_file(&path), WindowView::USUAL);

    let (before, revision) = (app.document().clone(), app.controller.revision());
    draw_in(&mut app, PreviewQuality::Draft);
    let frame = app.document().settings().frame_size();
    let drawn = app.fake_playback().state().output.height;
    assert_eq!(drawn, PreviewQuality::Draft.frame_size(frame).height());
    assert_eq!(app.controller.revision(), revision);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
    app.controller.undo().unwrap();
    assert_eq!(
        app.controller.view().preview_quality(),
        PreviewQuality::Draft
    );
    app.controller.redo().unwrap();
    assert_eq!(*app.document(), before);

    // Ctrl+S записывает выбор, хотя сам проект прежний, а второй раз писать уже нечего.
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    assert_eq!(in_file(&path).preview_quality, PreviewQuality::Draft);
    app.apply_file_choice(FileMenuChoice::Save);
    assert!(!app.controller.save_in_progress());

    app.apply_file_choice(FileMenuChoice::New);
    wait_for_save(&mut app);
    assert_eq!(
        app.controller.view().preview_quality(),
        PreviewQuality::Full
    );
    app.apply_file_choice(FileMenuChoice::Open);
    app.wait_for_opening();
    assert_eq!(
        app.controller.view().preview_quality(),
        PreviewQuality::Draft
    );
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}

/// Автосохранение приносит выбор в файл само и вопросов при закрытии не добавляет.
#[test]
fn autosave_keeps_the_view_without_an_edit() {
    let directory = TempDir::new("autosaved-view");
    let path = directory.file("film.fcreator");
    let writer = Box::new(AtomicProjectWriter::new());
    let mut app = app_with_files(None, Some(path.clone()), writer);
    edit_document(&mut app, 1.0);
    app.apply_file_choice(FileMenuChoice::Save);
    wait_for_save(&mut app);
    app.apply_file_choice(FileMenuChoice::ToggleAutosave);
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    app.save_flow().time_is_up();
    wait_for_save(&mut app);
    let after = fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(before, after, "писать нечего");

    draw_in(&mut app, PreviewQuality::Draft);
    app.save_flow().time_is_up();
    wait_for_save(&mut app);
    assert_eq!(in_file(&path).preview_quality, PreviewQuality::Draft);
    assert_eq!(app.controller.save_state(), SaveState::Saved);
}
