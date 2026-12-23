//! Вкладки инспектора в окне: какие предложены, что на них стоит и когда они меняются сами.
use super::{editing_tests::Window, random_edits_tests::drag};
use crate::editor::EditorCommand;
use crate::model::creative::{EffectInstance, EffectKind, EffectPlacement};
use crate::model::effects::BuiltInEffect;
use crate::model::project::{TrackKind, TrackState};
use crate::test_support::knob;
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

/// Коррекция ждёт на вкладке и ложится на клип от первого движения ручки. Мышь ведёт её дальше,
/// хотя эффект под ней появился только что, а отмена убирает всё одним шагом.
#[test]
fn a_correction_appears_from_the_first_touch() {
    let mut window = Window::new();
    let clip = window.video(0);
    let blur = EffectKind::from(BuiltInEffect::GaussianBlur);
    let add = EditorCommand::AddClipEffect {
        clip,
        kind: blur,
        placement: EffectPlacement::Last,
    };
    window.app().controller.apply(add).unwrap();
    window.app().state.select_clip(clip);
    window.settle();
    window.open_inspector_tab("Color");
    let stack = |window: &mut Window| {
        let document = window.app().document();
        let effects = document.clip(clip).unwrap().effects().instances();
        let id = |effect: &EffectInstance| effect.kind().settings().unwrap().effect().id();
        effects.iter().map(id).collect::<Vec<_>>()
    };
    let blur_only = stack(&mut window);
    assert_eq!(blur_only.len(), 1);

    let slider = window
        .harness
        .get_by_role_and_label(Role::Slider, "Exposure");
    let place = slider.rect();
    let start = place.center();
    let path = [10.0, 30.0, 50.0].map(|x| start + egui::vec2(x, 0.0));
    drag(&mut window, start, &path, egui::Modifiers::NONE);
    let role = Role::Slider;
    let moved = window
        .harness
        .get_by_role_and_label(role, "Exposure")
        .rect();
    assert_eq!(moved, place, "ручка не ушла из-под мыши");
    let found = stack(&mut window);
    assert_eq!(
        found,
        [knob("correction"), blur_only[0]],
        "цвет — до размытия"
    );
    let document = window.app().document();
    let correction = &document.clip(clip).unwrap().effects().instances()[0];
    let exposure = correction
        .kind()
        .settings()
        .unwrap()
        .value(knob("exposure"));
    let exposure = exposure.unwrap().number().unwrap();
    assert!(exposure > 1.0, "мышь довела ручку до конца: {exposure}");
    window.press(egui::Modifiers::CTRL, egui::Key::Z);
    assert_eq!(stack(&mut window), blur_only, "одна отмена");
}

/// Слой и титр правят цвет так же, как видео.
#[test]
fn a_title_is_corrected_too() {
    let mut window = Window::new();
    window.app().create_title();
    window.settle();
    window.open_inspector_tab("Color");
    assert!(has(&window, "Color correction") && has(&window, "Exposure"));
}

/// У нескольких клипов общей коррекции нет, и вкладка говорит об этом, а не показывает пустоту.
#[test]
fn several_clips_have_no_common_correction() {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    window.seek(1.0);
    window.press(egui::Modifiers::CTRL, egui::Key::B);
    let clips = [window.video(0), window.video(1)];
    window.app().state.set_selection(&clips, false);
    window.settle();
    window.open_inspector_tab("Color");
    assert!(has(&window, "Select a single clip to correct its color."));
    assert!(!has(&window, "Exposure"));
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
