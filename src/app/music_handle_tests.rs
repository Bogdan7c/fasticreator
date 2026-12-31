//! Ручки музыки руками: размер такта, имя и длина узора, имя инструмента. Перетаскивание числа — один шаг отмены, на
//! закрытой дорожке узор только смотрят, а брошенный набор имени ничего не меняет.
use super::{
    editing_tests::Window,
    note_tests::{drag, window_with},
};
use crate::{
    editor::EditorCommand,
    model::project::{TrackKind, TrackState},
};
use egui::{Key, Modifiers, PointerButton, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};

/// На сколько тянут число вправо: хватает, чтобы оно заметно выросло за несколько кадров.
const PULL: Vec2 = Vec2::new(40.0, 0.0);

/// Числовое поле подписано именем и значением: "Tempo: 120 BPM".
fn pull(window: &mut Window, field: &str) {
    let start = format!("{field}: ");
    let from = window
        .harness
        .get_all_by_role(Role::SpinButton)
        .find(|node| {
            let label = node.accesskit_node().label();
            label.is_some_and(|label| label.starts_with(&start))
        })
        .expect("поле числа")
        .rect()
        .center();
    drag(window, from, from + PULL);
}

fn undo(window: &mut Window) {
    window.press(Modifiers::CTRL, Key::Z);
}

fn open_menu(window: &mut Window, label: &str) {
    let chip = window.harness.get_by_role_and_label(Role::Button, label);
    chip.click_button(PointerButton::Secondary);
    window.settle();
}

fn pattern(window: &mut Window) -> (String, String) {
    let clips = window.clips(TrackKind::Audio);
    let performance = clips.iter().find_map(|clip| clip.performance());
    let (id, _) = performance.unwrap().pattern().unwrap();
    let pattern = window.app().document().patterns().get(id).unwrap();
    (pattern.name.clone(), format!("{:?}", pattern.length))
}

#[test]
fn pulling_the_tempo_is_one_step_of_undo() {
    let mut window = window_with("Bell");
    let tempo = |window: &mut Window| format!("{:?}", window.app().document().music().tempos());
    let before = tempo(&mut window);
    pull(&mut window, "Tempo");
    assert_ne!(tempo(&mut window), before, "число натянули");
    undo(&mut window);
    assert_eq!(tempo(&mut window), before);
}

#[test]
fn pulling_the_beats_is_one_step_of_undo() {
    let mut window = window_with("Bell");
    let beats = |window: &mut Window| window.app().document().music().meter().beats();
    pull(&mut window, "Beats in a bar");
    assert!(beats(&mut window) > 4, "число натянули");
    undo(&mut window);
    assert_eq!(beats(&mut window), 4);
}

#[test]
fn pulling_the_pattern_length_is_one_step_of_undo() {
    let mut window = window_with("Bell");
    let before = pattern(&mut window);
    open_menu(&mut window, "Pattern name");
    pull(&mut window, "Pattern length");
    assert_ne!(pattern(&mut window), before, "число натянули");
    window.press(Modifiers::NONE, Key::Escape);
    undo(&mut window);
    assert_eq!(pattern(&mut window), before);
}

#[test]
fn a_dropped_or_empty_name_changes_nothing() {
    let mut window = window_with("Bell");
    let before = pattern(&mut window);
    for (typed, last) in [("Another", Key::Escape), ("   ", Key::Enter)] {
        open_menu(&mut window, "Pattern name");
        window.click("Rename");
        let field = window
            .harness
            .get_by_role_and_label(Role::TextInput, "Pattern name");
        field.type_text(typed);
        window.settle();
        window.press(Modifiers::NONE, last);
        assert_eq!(pattern(&mut window), before, "набрали {typed:?}");
    }
}

#[test]
fn a_locked_track_does_not_offer_to_rename_its_pattern() {
    let mut window = window_with("Bell");
    let tracks = window.app().document().tracks().iter();
    let track = tracks
        .filter(|track| {
            track
                .clips()
                .iter()
                .any(|clip| clip.performance().is_some())
        })
        .map(|track| track.id())
        .next()
        .unwrap();
    window.app().apply_command(EditorCommand::SetTrackState {
        track,
        state: TrackState::Lock(true),
    });
    window.settle();
    open_menu(&mut window, "Pattern name");
    assert!(window.harness.query_by_label("Rename").is_none());
    assert!(window.harness.query_by_label("Pattern length").is_none());
}
