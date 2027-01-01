//! Возвращённая запись голоса ложится в библиотеку, смотрит на окно кто-нибудь или нет.
use super::*;
use crate::{app::editing_tests::Window, test_support::TempDir};
use media_engine::recording::leave_unfinished;

fn is_in_library(app: &EditorApp, file: &std::path::Path) -> bool {
    let document = app.controller.stored_document();
    let mut sources = document.media_sources().iter();
    sources.any(|own| own.asset_path() == file.to_str())
}

/// Велели вернуть и тут же свернули окно: кадров у него нет. Запись чинят и ввозят всё равно, а развернули окно — ждать ему больше нечего и карточка не висит.
#[test]
fn a_minimized_window_still_gets_the_restored_recording() {
    let home = TempDir::new("voice-minimized");
    let folder = home.file("Voice recordings");
    let file = leave_unfinished(&folder, 3);
    let mut window = Window::new();
    window.app().unfinished_voices.found = vec![FoundVoice {
        file: file.to_str().unwrap().to_owned(),
        seconds: 3.0,
        written_at: 0,
    }];
    window
        .app()
        .answer_unfinished_voices(UnfinishedAnswer::Restore);
    let restored = folder.join("Voice 1.wav");
    window.wait_while_minimized("записи", |app| is_in_library(app, &restored));
    window.wait_until("конца", |window| window.app().asked_works.is_empty());
    let app = window.app();
    let said = app.state.last_notice.clone().unwrap();
    assert!(said.contains("is restored"), "{said}");
    assert!(app.imports.jobs().is_empty(), "карточка осталась");
}
