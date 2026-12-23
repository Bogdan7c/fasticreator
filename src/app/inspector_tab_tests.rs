//! Вкладки инспектора в окне: какие предложены, что на них стоит и когда они меняются сами.
use super::editing_tests::Window;
use crate::editor::EditorCommand;
use crate::model::project::{TrackKind, TrackState};
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT as _, Queryable as _};

const TABS: [&str; 4] = ["Video", "Color", "Audio", "Info"];

/// Вкладки, которые сейчас видны, и открытая из них.
fn tabs(window: &Window) -> (Vec<&'static str>, Option<&'static str>) {
    let left = window.harness.ctx.content_rect().right() - 400.0;
    let mut open = None;
    let shown = TABS
        .into_iter()
        .filter(|label| {
            let mut nodes = window
                .harness
                .query_all_by_role_and_label(Role::Button, label);
            let Some(tab) = nodes.find(|node| node.rect().left() > left) else {
                return false;
            };
            if tab.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True) {
                open = Some(*label);
            }
            true
        })
        .collect();
    (shown, open)
}

fn has(window: &Window, label: &str) -> bool {
    window.harness.query_all_by_label(label).next().is_some()
}

#[test]
fn each_tab_keeps_its_own_controls() {
    let mut window = Window::new();
    let clip = window.video(0);
    let sound = window.clips(TrackKind::Audio)[0].id();
    window.app().state.set_selection(&[clip, sound], false);
    window.settle();
    assert_eq!(tabs(&window), (TABS.to_vec(), Some("Video")));
    assert!(has(&window, "Transform") && !has(&window, "Exposure"));
    window.open_inspector_tab("Color");
    assert!(has(&window, "Exposure") && !has(&window, "Transform"));
    window.open_inspector_tab("Audio");
    assert!(has(&window, "Clip volume") && !has(&window, "Exposure"));
    window.open_inspector_tab("Info");
    assert!(has(&window, "Starts at") && has(&window, "Location"));
    assert!(!has(&window, "Clip volume"));
}

/// Звук без картинки показывает свою вкладку, а выбранная раньше возвращается вместе с видео.
#[test]
fn a_clip_without_the_open_tab_does_not_change_the_choice() {
    let mut window = Window::new();
    let clip = window.video(0);
    let sound = window.clips(TrackKind::Audio)[0].id();
    window.app().state.set_selection(&[clip], false);
    window.settle();
    assert_eq!(tabs(&window).0, ["Video", "Color", "Info"]);
    window.open_inspector_tab("Color");
    window.app().state.set_selection(&[sound], false);
    window.settle();
    assert_eq!(tabs(&window), (vec!["Audio", "Info"], Some("Audio")));
    window.app().state.set_selection(&[clip], false);
    window.settle();
    assert_eq!(tabs(&window).1, Some("Color"));
}

/// Правка на вкладке Color доходит до документа, а отмена её возвращает.
#[test]
fn exposure_is_edited_on_the_color_tab() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    let slider = window
        .harness
        .get_by_role_and_label(Role::Slider, "Exposure");
    let at = slider.rect().right_center() - egui::vec2(12.0, 0.0);
    window.click_at(at, egui::PointerButton::Primary, egui::Modifiers::NONE);
    let exposure =
        |window: &mut Window| window.app().document().clip(clip).unwrap().style().exposure;
    assert!(exposure(&mut window) > 50.0);
    window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(exposure(&mut window), 0.0);
}

/// Титр без эффектов подсказывает, откуда их взять, а не показывает пустоту.
#[test]
fn an_empty_color_tab_says_what_to_do() {
    let mut window = Window::new();
    window.app().create_title();
    window.settle();
    window.open_inspector_tab("Color");
    assert!(has(
        &window,
        "Add an effect from the Effects library to change this picture."
    ));
}

/// Запертую дорожку не поправить ни с одной вкладки, а посмотреть сведения можно.
#[test]
fn info_is_readable_on_a_locked_track() {
    let mut window = Window::new();
    let clip = window.video(0);
    let tracks = window.app().document().tracks().iter();
    let track = tracks
        .filter(|track| track.clip(clip).is_some())
        .map(|track| track.id())
        .next();
    let lock = EditorCommand::SetTrackState {
        track: track.expect("клип стоит на дорожке"),
        state: TrackState::Lock(true),
    };
    window.app().controller.apply(lock).unwrap();
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Info");
    assert!(has(&window, "Location") && has(&window, "Duration"));
}
