//! Рука важнее просьбы: начатого человеком она не обрывает, не подтверждает и не закрывает.
use super::*;
use crate::{
    app::{editing_tests::Window, record_tests, title_actions::typing_tests},
    state::canvas::CanvasMode,
    test_support::TempDir,
    ui::file_menu::FileMenuChoice,
};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use kernel::reasons;
use protocol::window::WindowBusy;

/// Место и показ не меняются, и сказано, чем занят человек. В окне при этом не изменилось ничего, и в истории тоже.
fn is_refused(desk: &mut Desk, doing: WindowBusy) {
    let before = uncounted(desk.state());
    let revision = desk.app().controller.revision();
    assert_eq!(before.busy, Some(doing));
    for (action, input) in [
        ("window.show", json!({ "place": before.place })),
        ("player.seek", json!({ "at": "7s" })),
        ("player.play", json!({ "from": "7s" })),
        ("player.pause", json!({})),
        ("player.listen_without_gaps", json!({})),
    ] {
        let refusal = desk.refusal(action, input);
        assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
        assert_eq!(refusal.details["doing"], json!(doing), "{action}");
        assert!(refusal.may_retry(), "{action}");
    }
    assert_eq!(
        desk.app().controller.revision(),
        revision,
        "попало в историю"
    );
    let after = uncounted(desk.state());
    if before.player.is_playing {
        // Показ шёл сам, вместе с рукой, и идёт дальше.
        assert!(after.player.is_playing);
    } else {
        assert_eq!(after, before);
    }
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
    assert!(desk.app().controller.gesture_active(), "жест оборвали");
    desk.window().harness.event(Event::PointerButton {
        pos: at + egui::vec2(30.0, 0.0),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    desk.window().settle();
    assert_eq!(desk.state().busy, None);
    desk.done("player.seek", json!({ "at": "7s" }));
}

/// Клип ещё обрезают, а программа просит показ с места, где его нет: обрезка открыта, и Apply никто не нажал.
#[test]
fn a_crop_is_not_interrupted() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    desk.window().press(Modifiers::SHIFT, Key::C);
    is_refused(&mut desk, WindowBusy::Crop);
    assert_eq!(desk.app().state.canvas.mode(), CanvasMode::Crop);
}

/// Человек ведёт клип, и рука записывается. Чужая остановка не кончает дубля.
#[test]
fn a_take_goes_on() {
    let mut scene = record_tests::scene();
    scene.arm();
    let right = Vec2::new(15.0, 0.0);
    let from = scene.picture();
    let at = scene.glide(from, [right; 4]);
    let clip = scene.clip;
    let mut desk = Desk::around(scene.window);
    let length = |desk: &mut Desk| {
        let take = desk.app().state.recording.take();
        take.map(|take| take.length)
    };
    let before = length(&mut desk).expect("дубль не начался");
    is_refused(&mut desk, WindowBusy::MotionRecording);
    let after = length(&mut desk).expect("дубль оборвали");
    assert!(after > before);
    desk.window().harness.event(Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    desk.window().settle();
    let recorded = desk.app().document().clip(clip).unwrap();
    let track = recorded.keyframe_track(crate::model::keyframe::KeyframeParameter::Position);
    assert!(track.is_some(), "дубль пропал");
}

/// Набирают титр на кадре: чужой пуск закрыл бы его, а набранное осталось бы без продолжения.
#[test]
fn a_title_being_typed_stays_open() {
    let (harness, clip) = typing_tests::typing_in("Title");
    let mut desk = Desk::around(Window { harness });
    is_refused(&mut desk, WindowBusy::Typing);
    let writing = *desk.app().state.title_tool.writing().unwrap();
    assert_eq!(writing.clip, clip);
}

/// Число в инспекторе ещё набирают, а ручка его движется вместе с плейхедом: набранное не пропало, и Enter его записал.
#[test]
fn a_number_being_typed_is_kept() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    let opacity = crate::model::keyframe::KeyframeParameter::Style(
        crate::model::keyframe::StyleParameter::Opacity,
    );
    for (at, value) in [(1.0, 20.0), (3.0, 90.0)] {
        desk.run(EditorCommand::SetClipKeyframe {
            clip: first,
            parameter: opacity,
            at: seconds(at),
            value: value.into(),
        });
    }
    desk.window().harness.set_size(Vec2::new(1700.0, 1100.0));
    desk.app().state.select_clip(first);
    desk.window().seek(1.0);
    let harness = &desk.window().harness;
    let slider = harness
        .get_by_role_and_label(Role::Slider, "Opacity")
        .rect();
    let number = Pos2::new(slider.right() + 30.0, slider.center().y);
    desk.window()
        .click_at(number, PointerButton::Primary, Modifiers::NONE);
    desk.window().harness.event(Event::Text("55".to_owned()));
    desk.window().settle();
    is_refused(&mut desk, WindowBusy::Typing);
    desk.window().press(Modifiers::NONE, Key::Enter);
    let clip = desk.app().document().clip(first).unwrap();
    assert_eq!(clip.evaluated_style_at(seconds(1.0)).opacity, 55.0);
}

/// Поле поиска ничего не теряет, но отличить его от прочих окно не берётся.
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
    let refused = desk.queued(
        |client| client.seek("3s"),
        |desk| desk.app().apply_actions(vec![EditorAction::BeginGesture]),
    );
    let refused = refused.unwrap_err();
    let refusal = refused.refusal().unwrap();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::WINDOW_BUSY));
    assert_eq!(refusal.details["doing"], json!(WindowBusy::Gesture));
    assert_eq!(desk.state().player.at, "0s");
}

/// Клавиша и просьба пришли в одном кадре. Нажимали, глядя на прежний: сперва пробел пускает показ, и только потом программа
/// просит того же — а не наоборот, когда пробел остановил бы пущенное ею.
#[test]
fn a_key_of_the_same_frame_goes_first() {
    let mut desk = Desk::new();
    let first = desk.video(0);
    desk.app().state.select_clip(first);
    let played = desk.queued(
        |client| client.play(&Default::default()),
        |desk| {
            let harness = &mut desk.window().harness;
            for pressed in [true, false] {
                harness.event(Event::Key {
                    key: Key::Space,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                });
            }
            harness.step();
        },
    );
    played.unwrap();
    assert!(
        desk.app().state.player.is_playing(),
        "пробел остановил чужое"
    );
    assert_eq!(desk.app().fake_playback().state().plays, 1);
    desk.done("player.pause", json!({}));

    // Delete нажат по клипу, который человек видел, а место программа сменила уже после.
    let place = protocol::Place::root(desk.app().controller.make_variant("Try").unwrap());
    let shown = desk.queued(
        |client| client.act("window.show", json!({ "place": place })),
        |desk| {
            let harness = &mut desk.window().harness;
            harness.key_press(Key::Delete);
            harness.step();
        },
    );
    shown.unwrap();
    assert_eq!(desk.count(TrackKind::Video), 2, "стёрто в другой ветке");
    assert!(desk.app().show_variant(protocol::VariantId::MAIN));
    desk.window().settle();
    assert_eq!(desk.count(TrackKind::Video), 1);
}
