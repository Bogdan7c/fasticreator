//! Ряды ключей и сетку нот свернули, а выбранное в них осталось выбранным: его не видно, и Delete его не трогает. На клип под ним он
//! не переезжает: человек выбирал ключ, а не весь клип.
use crate::{
    app::editing_tests::{PRIMARY, Window, seconds},
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, StyleParameter},
    },
    state::last_choice::LastChoice,
};
use egui::{Key, Modifiers, Pos2};
use egui_kittest::kittest::Queryable as _;

const NONE: Modifiers = Modifiers::NONE;
const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);
/// Кнопка на панели таймлайна, которая раскрывает и сворачивает ряды ключей.
const LANES: &str = "Show keyframe lanes";

/// Ролик с ключом непрозрачности: ряды раскрыты кнопкой, по ключу щёлкнули.
fn with_a_chosen_key() -> (Window, ClipId) {
    let mut window = Window::new();
    let clip = window.video(0);
    window.app().state.select_clip(clip);
    let key = EditorCommand::SetClipKeyframe {
        clip,
        parameter: OPACITY,
        at: seconds(1.0),
        value: 40.0.into(),
    };
    window.app().apply_actions(vec![EditorAction::Command(key)]);
    window.settle();
    window.click(LANES);
    let on_key = lowest(&window, "Keyframe: Opacity at 1.00 s");
    window.click_at(on_key, PRIMARY, NONE);
    assert_eq!(window.app().state.last_choice(), LastChoice::Keys);
    (window, clip)
}

fn lowest(window: &Window, label: &str) -> Pos2 {
    let named = window.harness.get_all_by_label_contains(label);
    let places = named.map(|node| node.rect().center());
    places.max_by(|one, two| one.y.total_cmp(&two.y)).unwrap()
}

fn keys(window: &mut Window, clip: ClipId) -> Option<usize> {
    let clip = window.app().document().clip(clip)?;
    let track = clip.keyframe_track(OPACITY);
    Some(track.map_or(0, |track| track.keys().len()))
}

#[test]
fn a_key_hidden_by_folding_its_rows_is_neither_deleted_nor_traded_for_its_clip() {
    let roads = [
        (NONE, Key::Delete),
        (Modifiers::SHIFT, Key::Delete),
        (NONE, Key::Backspace),
        (Modifiers::CTRL, Key::X),
    ];
    for (modifiers, key) in roads {
        let (mut window, clip) = with_a_chosen_key();
        window.click(LANES);
        window.app().state.last_notice = None;
        window.press(modifiers, key);
        assert_eq!(keys(&mut window, clip), Some(1), "{modifiers:?} {key:?}");
        let notice = window.app().state.last_notice.clone();
        assert!(notice.is_some(), "окно промолчало: {modifiers:?} {key:?}");
        assert!(window.app().clipboard.is_none());
    }
}

/// Раскрыли снова — выбран тот же ключ, и стирают его.
#[test]
fn the_key_is_deleted_again_once_its_rows_are_unfolded() {
    let (mut window, clip) = with_a_chosen_key();
    window.click(LANES);
    window.press(NONE, Key::Delete);
    window.click(LANES);
    assert_eq!(window.app().state.last_choice(), LastChoice::Keys);
    window.press(NONE, Key::Delete);
    assert_eq!(keys(&mut window, clip), Some(0));
}
