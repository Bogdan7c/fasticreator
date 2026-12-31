//! Ручки музыки руками: размер такта, имя и длина узора, имя инструмента. Перетаскивание числа — один шаг отмены, на
//! закрытой дорожке узор только смотрят, а брошенный набор имени ничего не меняет.
use super::{
    editing_tests::{PRIMARY, Window},
    note_tests::{drag, window_with},
};
use crate::{
    editor::EditorCommand,
    model::project::{MusicEdit, PatternEdit, TrackKind, TrackState},
    ui::notices,
};
use egui::{Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use sound::{Anchor, Beat, Meter};

/// На сколько тянут число вправо: хватает, чтобы оно заметно выросло за несколько кадров.
const PULL: Vec2 = Vec2::new(40.0, 0.0);

/// Числовое поле подписано именем и значением: "Tempo: 120 BPM".
pub(super) fn number_place(window: &Window, field: &str) -> Pos2 {
    let start = format!("{field}: ");
    window
        .harness
        .get_all_by_role(Role::SpinButton)
        .find(|node| {
            let label = node.accesskit_node().label();
            label.is_some_and(|label| label.starts_with(&start))
        })
        .expect("поле числа")
        .rect()
        .center()
}

fn pull(window: &mut Window, field: &str) {
    let from = number_place(window, field);
    drag(window, from, from + PULL);
}

/// Щелчок открывает набор числа.
fn type_number_field(window: &mut Window, field: &str) {
    let at = number_place(window, field);
    window.click_at(at, PRIMARY, Modifiers::NONE);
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

/// Узор клипа получает имя не от этого поля: так приходит правка другой программы.
fn renamed_elsewhere(window: &mut Window, name: &str) {
    let clips = window.clips(TrackKind::Audio);
    let performance = clips.iter().find_map(|clip| clip.performance());
    let (pattern, _) = performance.unwrap().pattern().unwrap();
    window.app().apply_command(EditorCommand::EditPattern {
        pattern,
        edit: PatternEdit::Rename(name.to_owned()),
    });
    window.settle();
}

/// Щелчок по пустому месту шапки сетки: поле теряет фокус.
fn click_away(window: &mut Window) {
    window.click("Draw notes here");
}

fn begin_renaming(window: &mut Window) {
    open_menu(window, "Pattern name");
    window.click("Rename");
}

fn type_name(window: &mut Window, typed: &str) {
    let field = window
        .harness
        .get_by_role_and_label(Role::TextInput, "Pattern name");
    field.type_text(typed);
    window.settle();
}

fn is_typing(window: &Window) -> bool {
    let field = window
        .harness
        .query_by_role_and_label(Role::TextInput, "Pattern name");
    field.is_some()
}

fn said(window: &mut Window) -> Option<String> {
    window.app().state.last_notice.clone()
}

#[test]
fn a_name_changed_meanwhile_is_not_overwritten() {
    // Ничего не набрали: чужое имя остаётся, и сказать не о чем.
    let mut window = window_with("Bell");
    begin_renaming(&mut window);
    renamed_elsewhere(&mut window, "Theirs");
    click_away(&mut window);
    assert_eq!(pattern(&mut window).0, "Theirs");
    assert_ne!(
        said(&mut window).as_deref(),
        Some(notices::NAME_CHANGED_WHILE_TYPED)
    );
    // Набрали: набранное отброшено, и об этом сказано.
    begin_renaming(&mut window);
    type_name(&mut window, "Mine");
    renamed_elsewhere(&mut window, "Theirs again");
    assert!(!is_typing(&window));
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(pattern(&mut window).0, "Theirs again");
    assert_eq!(
        said(&mut window).as_deref(),
        Some(notices::NAME_CHANGED_WHILE_TYPED)
    );
}

#[test]
fn a_draft_leaves_with_its_owner_and_does_not_take_the_keyboard_back() {
    let mut window = window_with("Bell");
    let before = pattern(&mut window);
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
    let lock = |window: &mut Window, is_locked| {
        window.app().apply_command(EditorCommand::SetTrackState {
            track,
            state: TrackState::Lock(is_locked),
        });
        window.settle();
    };
    begin_renaming(&mut window);
    type_name(&mut window, "Lost");
    lock(&mut window, true);
    assert!(!is_typing(&window));
    lock(&mut window, false);
    assert!(!is_typing(&window), "старый набор не вернулся");
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(pattern(&mut window), before);
    // Сетку свернули посреди набора и развернули снова.
    begin_renaming(&mut window);
    type_name(&mut window, "Lost");
    window.app().state.timeline.notes.choices.open = false;
    window.settle();
    window.app().state.timeline.notes.choices.open = true;
    window.settle();
    assert!(!is_typing(&window));
    assert_eq!(pattern(&mut window), before);
}

#[test]
fn a_new_renaming_does_not_remember_the_typing_of_the_last() {
    let mut window = window_with("Bell");
    let before = pattern(&mut window);
    begin_renaming(&mut window);
    type_name(&mut window, "Dropped");
    // Набранное egui запоминает в историю отмены не сразу, а постояв без перемен.
    for _ in 0..16 {
        window.harness.step();
    }
    window.press(Modifiers::NONE, Key::Escape);
    begin_renaming(&mut window);
    window.press(Modifiers::CTRL | Modifiers::COMMAND, Key::Z);
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(pattern(&mut window), before);
}

/// Узор в четыре четверти при размере 3/4 показан округлённым: подтверждение без набора его не трогает.
#[test]
fn enter_on_an_untouched_length_keeps_every_quarter() {
    let mut window = window_with("Bell");
    let clips = window.clips(TrackKind::Audio);
    let performance = clips.iter().find_map(|clip| clip.performance());
    let (id, _) = performance.unwrap().pattern().unwrap();
    let four = Anchor::Beat(Beat::new(4, 0, 1));
    window.app().apply_command(EditorCommand::EditPattern {
        pattern: id,
        edit: PatternEdit::SetLength(four),
    });
    let meter = Meter::new(3, 4).unwrap();
    window
        .app()
        .apply_command(EditorCommand::EditMusic(MusicEdit::Meter(meter)));
    window.settle();
    let before = pattern(&mut window);
    open_menu(&mut window, "Pattern name");
    type_number_field(&mut window, "Pattern length");
    window.press(Modifiers::NONE, Key::Enter);
    assert_eq!(pattern(&mut window), before);
}
