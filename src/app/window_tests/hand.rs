//! Рука важнее просьбы: начатого человеком она не обрывает, а пустить и остановить можно и под рукой.
use super::*;
use crate::{state::canvas::CanvasMode, test_support::TempDir, ui::file_menu::FileMenuChoice};
use egui::{Event, Key, Modifiers, PointerButton, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use kernel::reasons;
use protocol::window::WindowBusy;

/// Всё, что меняет выбранное и открытое, отказано, и сказано чем занят человек. В окне при этом не изменилось ничего.
fn is_refused(desk: &mut Desk, doing: WindowBusy) {
    let before = uncounted(desk.state());
    assert_eq!(before.busy, Some(doing));
    for (action, input) in [
        ("window.show", json!({ "inside": "nothing" })),
        ("window.select", json!({ "choose": "nothing" })),
        ("window.range", json!({ "choose": "nothing" })),
        ("player.seek", json!({ "at": "1s" })),
        ("player.listen_without_gaps", json!({})),
    ] {
        let refusal = desk.refusal(action, input);
        assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
        assert_eq!(refusal.details["doing"], json!(doing), "{action}");
        assert!(refusal.may_retry(), "{action}");
    }
    assert_eq!(uncounted(desk.state()), before);
}

/// Пустить и остановить можно: ни жеста, ни набора это не обрывает.
fn may_play_and_pause(desk: &mut Desk) {
    desk.done("player.play", json!({}));
    assert!(desk.app().state.player.is_playing());
    desk.done("player.pause", json!({}));
    assert!(!desk.app().state.player.is_playing());
}

#[test]
fn a_gesture_is_not_interrupted() {
    let mut desk = Desk::new();
    let at = desk.window().point_at(6.0);
    let harness = &mut desk.window().harness;
    harness.event(Event::PointerMoved(at));
    harness.step();
    harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    harness.event(Event::PointerMoved(at + egui::vec2(30.0, 0.0)));
    harness.step();
    harness.step();
    assert!(desk.app().controller.gesture_active(), "клип не поехал");
    is_refused(&mut desk, WindowBusy::Gesture);
    may_play_and_pause(&mut desk);
    assert!(desk.app().controller.gesture_active(), "жест оборвали");
    desk.window().harness.event(Event::PointerButton {
        pos: at + egui::vec2(30.0, 0.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    desk.window().settle();
    assert_eq!(desk.state().busy, None);
    desk.done("window.select", json!({ "choose": "nothing" }));
}

#[test]
fn a_crop_is_not_interrupted() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    desk.window().press(Modifiers::SHIFT, Key::C);
    is_refused(&mut desk, WindowBusy::Crop);
    may_play_and_pause(&mut desk);
    assert_eq!(desk.app().state.canvas.mode(), CanvasMode::Crop);
}

#[test]
fn typing_is_not_interrupted() {
    let mut desk = Desk::new();
    let harness = &mut desk.window().harness;
    let field = harness.get_all_by_role(Role::TextInput).next();
    field.expect("поле поиска в библиотеке").focus();
    harness.step();
    harness.step();
    assert!(harness.ctx.egui_wants_keyboard_input());
    is_refused(&mut desk, WindowBusy::Typing);
    may_play_and_pause(&mut desk);
    assert!(desk.window().harness.ctx.egui_wants_keyboard_input());
}

/// Вопрос и запись голоса не пускают и показ: ответить может только человек, а музыка из колонок попала бы в запись.
#[test]
fn a_question_stops_even_playing() {
    let mut desk = Desk::new();
    desk.run(EditorCommand::AddMarker { at: seconds(1.0) });
    desk.app().apply_file_choice(FileMenuChoice::New, 0.0);
    desk.window().settle();
    assert!(desk.app().save.question().is_some());
    is_refused(&mut desk, WindowBusy::Question);
    for action in ["player.play", "player.pause"] {
        assert_eq!(desk.refused(action, json!({})), reasons::WINDOW_BUSY);
    }
    assert!(desk.app().save.question().is_some(), "вопрос закрыли");
    assert!(!desk.app().state.player.is_playing());
}

/// Микрофон здесь ненастоящий.
#[test]
fn a_voice_recording_is_not_touched() {
    let mut desk = Desk::new();
    let folder = TempDir::new("window-voice");
    desk.app().data_folder = Some(folder.path().to_owned());
    desk.app().toggle_voice_recording();
    desk.window().harness.step();
    assert!(desk.app().voice.is_some());
    is_refused(&mut desk, WindowBusy::VoiceRecording);
    for action in ["player.play", "player.pause"] {
        assert_eq!(desk.refused(action, json!({})), reasons::WINDOW_BUSY);
    }
    assert!(desk.app().voice.is_some(), "запись оборвали");
}

/// Форма вывода видна программе, а имя файла — только той, которой открыты имена.
#[test]
fn an_open_form_is_told_and_its_file_name_is_not() {
    let mut desk = Desk::new();
    desk.app().open_export();
    desk.window().settle();
    let form = desk.state().export.unwrap();
    assert_eq!((form.files, form.to.as_str()), (1, "8.000"));
    assert!(form.path.is_some_and(|path| path.contains("Untitled")));
    let stranger = desk.bench.guest("Watcher", vec![grant(Right::ReadProject)]);
    let form = stranger.window().unwrap().export.unwrap();
    assert_eq!(form.path, None);
    assert_eq!(desk.state().busy, Some(WindowBusy::Question));
}

/// Просьбу приняли, пока человек был свободен, а взялось за неё окно, когда он уже начал: решает окно, а не прежний снимок.
#[test]
fn a_hand_that_came_first_is_not_interrupted() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let input = json!({ "choose": { "clips": [clip(first)] } });
    let refused = desk.queued(
        |client| client.act("window.select", input),
        |desk| desk.app().apply_actions(vec![EditorAction::BeginGesture]),
    );
    let refused = refused.unwrap_err();
    let refusal = refused.refusal().unwrap();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    assert_eq!(refusal.details["doing"], json!(WindowBusy::Gesture));
    assert!(desk.app().state.selection().clips().is_empty());
}
