//! Поиск и фильтр библиотеки так, как ими пользуется человек.

use super::EditorApp;
use super::tests::HEADLESS_WINDOW;
use crate::config::AppConfig;
use crate::library::{CardFilter, CardKey, LibraryTab};
use egui::Key;
use egui_kittest::{Harness, kittest::Queryable as _};

fn window() -> Harness<'static, EditorApp> {
    let mut window = Harness::builder()
        .with_size(HEADLESS_WINDOW)
        .build_ui_state(
            |ui, app: &mut EditorApp| app.compose(ui),
            EditorApp::for_tests(AppConfig::default()),
        );
    window.step();
    window
}

fn open_tab(window: &mut Harness<'_, EditorApp>, tab: LibraryTab) {
    window
        .get_all_by_label(tab.label())
        .next()
        .expect("вкладка нарисована")
        .click();
    window.step();
    window.step();
}

fn type_in_search(window: &mut Harness<'_, EditorApp>, text: &str) {
    // Поиск — первое поле ввода окна.
    window
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("поиск нарисован")
        .focus();
    window.step();
    window.event(egui::Event::Text(text.to_owned()));
    window.step();
    assert_eq!(window.state().state.library.query.search, text);
}

/// Искали эффект, перешли к файлам: файлы на месте, а не «ничего не найдено».
#[test]
fn search_does_not_follow_to_another_tab() {
    let mut window = window();
    open_tab(&mut window, LibraryTab::Effects);
    type_in_search(&mut window, "blur");
    assert!(
        window.query_by_label("Sharpen").is_none(),
        "поиск сузил список"
    );
    open_tab(&mut window, LibraryTab::Media);
    assert_eq!(window.state().state.library.query.search, "");
    assert!(!window.state_mut().state.library.card_keys_mut().is_empty());
}

#[test]
fn search_is_cleared_by_the_cross_and_by_escape() {
    let mut window = window();
    assert!(window.query_by_label("Clear search").is_none());
    type_in_search(&mut window, "nothing-like-this");
    window.get_by_label("Clear search").click();
    window.step();
    window.step();
    assert_eq!(window.state().state.library.query.search, "");

    type_in_search(&mut window, "again");
    window.key_press(Key::Escape);
    window.step();
    assert_eq!(window.state().state.library.query.search, "");
}

/// Фильтр «только видео» принадлежит вкладке файлов и не прячет звук на вкладке звука.
#[test]
fn video_filter_does_not_empty_the_audio_tab() {
    let mut window = window();
    let cards = |window: &mut Harness<'_, EditorApp>| {
        window.state_mut().state.library.card_keys_mut().len()
    };
    open_tab(&mut window, LibraryTab::Audio);
    let audio = cards(&mut window);
    assert!(audio > 0, "в наборе данных есть звук");
    window
        .state_mut()
        .state
        .library
        .set_filter(CardFilter::Video);
    window.step();
    assert_eq!(cards(&mut window), audio);
}

/// Имя файла — часть карточки: по нему выбирают и в сетке, и в списке.
#[test]
fn clicking_the_file_name_selects_the_card() {
    for list_view in [false, true] {
        let mut window = window();
        if list_view {
            window.state_mut().state.library.toggle_view();
        }
        window.step();
        let key = window.state_mut().state.library.card_keys_mut()[0];
        let CardKey::Source(media) = key else {
            panic!("в наборе данных готовые файлы")
        };
        let name = window
            .state()
            .document()
            .media_source(media)
            .unwrap()
            .name()
            .to_owned();
        assert!(!window.state().state.library.is_card_selected(key));
        // На дорожке клип с тем же именем, но подпись карточки рисуется раньше.
        let caption = window
            .get_all_by_role_and_label(egui::accesskit::Role::Label, &name)
            .next()
            .expect("имя подписано")
            .rect();
        let at = caption.left_center() + egui::vec2(10.0, 0.0);
        window.hover_at(at);
        window.step();
        for pressed in [true, false] {
            window.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            window.step();
        }
        assert!(
            window.state().state.library.is_card_selected(key),
            "список: {list_view}"
        );
    }
}

/// Файл не прочитался: карточку можно убрать, а не жить с ней до закрытия программы.
#[test]
fn a_failed_card_can_be_removed() {
    let mut window = window();
    open_tab(&mut window, LibraryTab::Media);
    let app = window.state_mut();
    app.fake_files
        .answer(crate::session::works::fake::FileAnswer::Unreadable);
    app.enqueue_imports(&[crate::media::MediaPath::new("/nowhere/broken.mp4").unwrap()]);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while window.state().imports().jobs()[0].failure().is_none() {
        assert!(std::time::Instant::now() < deadline, "отказа не дождались");
        window.step();
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    window.step();
    let dismiss = window
        .get_by_label("Remove this file from the list")
        .rect()
        .center();
    window.get_by_label("Retry analysis");
    window.event(egui::Event::PointerMoved(dismiss));
    window.step();
    for pressed in [true, false] {
        window.event(egui::Event::PointerButton {
            pos: dismiss,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        window.step();
    }
    assert!(window.state().imports().jobs().is_empty());
}
