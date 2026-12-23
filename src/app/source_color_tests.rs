//! Профиль цвета файла так, как его выбирает человек: инспектор, меню карточки, папка, отмена.
use super::editing_tests::{Window, seconds};
use crate::editor::{EditorAction, EditorCommand};
use crate::model::ids::MediaId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::source_color::SourceColor;
use color::Profile;
use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton, Rect};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const LOG: SourceColor = SourceColor::Profile(Profile::SLog3Cine);
const LOG_LABEL: &str = "S-Log3 / S-Gamut3.Cine";
/// Ниже этой линии в окне теста лежит таймлайн.
const TIMELINE_TOP: f32 = 440.0;

/// Ролик с клипом и ещё два файла: сосед по папке и файл из другой папки.
fn window() -> (Window, [MediaId; 3]) {
    let mut window = Window::new();
    for path in ["/tmp/second.mp4", "/other/third.mp4"] {
        let streams = MediaStreams::only(MediaKind::Video);
        let spec = MediaSourceSpec::new(path, streams, seconds(5.0)).with_path(path);
        let add = EditorCommand::AddMediaSource { spec };
        window.app().apply_actions(vec![EditorAction::Command(add)]);
    }
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    let sources = window.app().document().media_sources();
    let ids = std::array::from_fn(|index| sources[index].id());
    (window, ids)
}

fn colors(window: &mut Window) -> Vec<SourceColor> {
    let sources = window.app().document().media_sources().iter();
    sources.map(|source| source.color()).collect()
}

/// Открывает список профилей в инспекторе; `shown` — что в нём выбрано сейчас.
fn open_list(window: &mut Window, shown: &str) {
    let act = |window: &Window, act: fn(&egui_kittest::Node<'_>)| {
        let mut lists = window.harness.get_all_by_role(Role::ComboBox);
        let list = lists.find(|node| node.accesskit_node().value().as_deref() == Some(shown));
        act(&list.unwrap_or_else(|| panic!("нет списка «{shown}»")));
    };
    // Раздел цвета лежит ниже края окна.
    act(window, |list| list.scroll_to_me());
    window.settle();
    act(window, |list| list.click());
    window.settle();
}

fn choose(window: &mut Window, label: &str) {
    window.harness.get_by_label(label).scroll_to_me();
    window.settle();
    window.click(label);
}

#[test]
fn the_inspector_sets_the_profile_and_undo_returns_it() {
    let (mut window, [first, ..]) = window();
    let picture = |window: &mut Window| {
        let source = window.app().document().media_source(first).unwrap();
        (source.picture_key(), source.content_key())
    };
    let before = picture(&mut window);
    open_list(&mut window, "From file");
    choose(&mut window, LOG_LABEL);
    let plain = SourceColor::AsRecorded;
    assert_eq!(colors(&mut window), [LOG, plain, plain]);
    // Миниатюры нужны новые, а звук файла прежний: волну заново не считают.
    let after = picture(&mut window);
    assert_ne!(after.0, before.0);
    assert_eq!(after.1, before.1);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(colors(&mut window), [plain; 3]);
    assert_eq!(picture(&mut window), before);
}

#[test]
fn one_click_covers_the_folder_and_one_undo_returns_it() {
    let (mut window, _) = window();
    open_list(&mut window, "From file");
    choose(&mut window, LOG_LABEL);
    open_list(&mut window, LOG_LABEL);
    window.click("Use for 2 files in folder");
    let plain = SourceColor::AsRecorded;
    assert_eq!(colors(&mut window), [LOG, LOG, plain]);
    let notice = window.app().state.last_notice.clone().unwrap();
    assert!(format!("{notice:?}").contains("2 files"), "{notice:?}");
    // Вся папка уже такая: предлагать нечего.
    open_list(&mut window, LOG_LABEL);
    let offer = window.harness.query_by_label_contains("files in folder");
    assert!(offer.is_none());
    window.press(Modifiers::NONE, Key::Escape);
    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(colors(&mut window), [LOG, plain, plain]);
}

#[test]
fn a_library_card_offers_the_same_list() {
    let (mut window, _) = window();
    let card = |window: &Window| -> Rect {
        let nodes = window.harness.get_all_by_label_contains("third.mp4");
        nodes
            .map(|node| node.rect())
            .find(|rect| rect.top() < TIMELINE_TOP)
            .expect("нет карточки файла")
    };
    let at = card(&window).center();
    window.click_at(at, PointerButton::Secondary, Modifiers::NONE);
    // Такая же подпись есть в инспекторе, но она не кнопка.
    let harness = &window.harness;
    let row = harness.get_by_role_and_label(Role::Button, "Color profile");
    row.click();
    window.settle();
    choose(&mut window, "V-Log / V-Gamut");
    let plain = SourceColor::AsRecorded;
    let chosen = SourceColor::Profile(Profile::VLog);
    assert_eq!(colors(&mut window), [plain, plain, chosen]);
}
