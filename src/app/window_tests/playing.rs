//! Показ: пустить, остановить, встать на время. Повтор безвреден, а нельзя — сказано почему.
use super::*;
use crate::{
    app::transcript_tests::{say, window},
    engine::speech::fake::FakeSpeech,
    library::LibraryTab,
    ui::settings::SettingsAction,
    workspace::{PanelId, WorkspaceAction},
};
use egui::{Key, Modifiers};
use kernel::reasons;
use media_engine::transcript::SpeechProgress;
use model_store::Presence;
use operations::reasons as language;
use protocol::window::PlayerSound;

/// Пробел и просьба дают один снимок: место, скорость и всё прочее те же.
#[test]
fn a_key_and_a_wish_play_the_same() {
    let mut desk = Desk::new();
    desk.window().seek(2.0);
    let stood = uncounted(desk.state());
    desk.window().press(Modifiers::NONE, Key::Space);
    let by_hand = desk.app().state.player.clone();
    assert!(by_hand.is_playing());
    let told_by_hand = desk.state().player;
    desk.window().press(Modifiers::NONE, Key::Space);
    desk.done("player.seek", json!({ "at": "2s" }));
    assert_eq!(uncounted(desk.state()), stood);
    desk.done("player.play", json!({}));
    let told = desk.state().player;
    assert!(told.is_playing);
    assert_eq!(told.rate, told_by_hand.rate);
    assert_eq!(told.until, told_by_hand.until);
    assert_eq!(told.sound, told_by_hand.sound);
}

/// Пустить дважды — не остановить и не начать заново. Остановить дважды — тоже.
#[test]
fn asking_twice_changes_nothing() {
    let mut desk = Desk::new();
    desk.done("player.play", json!({}));
    let plays = desk.app().fake_playback().state().plays;
    desk.done("player.play", json!({}));
    assert!(desk.app().state.player.is_playing());
    assert_eq!(desk.app().fake_playback().state().plays, plays);
    desk.done("player.pause", json!({}));
    let at = desk.state().player.at;
    desk.done("player.pause", json!({}));
    let state = desk.state().player;
    assert_eq!((state.is_playing, state.at), (false, at));
}

/// Кусок играют один раз и встают на его конце, в обе стороны.
#[test]
fn a_piece_is_played_once() {
    let mut desk = Desk::new();
    desk.done(
        "player.play",
        json!({ "from": "1s", "until": "2s", "rate": 2.0 }),
    );
    let told = desk.state().player;
    assert_eq!((told.rate, told.until.as_deref()), (2.0, Some("2s")));
    for _ in 0..200 {
        desk.window().harness.step();
    }
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.at.as_str()), (false, "2s"));
    desk.done(
        "player.play",
        json!({ "from": "3s", "until": "1.5s", "rate": -1.0 }),
    );
    for _ in 0..200 {
        desk.window().harness.step();
    }
    assert_eq!(desk.state().player.at, "1.5s");
}

/// Прыжок за конец, отрезок задом наперёд, невозможная скорость, пустая сторона — отказы с пределами, а место прежнее.
#[test]
fn impossible_wishes_are_refused_and_nothing_moves() {
    let mut desk = Desk::new();
    desk.done("player.seek", json!({ "at": "3s" }));
    let refusal = desk.refusal("player.seek", json!({ "at": "60s" }));
    assert_eq!(
        refusal.reason.as_deref(),
        Some(language::VALUE_OUT_OF_RANGE)
    );
    assert_eq!(refusal.details["most"], json!("8s"));
    assert_eq!(refusal.field.as_deref(), Some("at"));
    for (action, input, reason) in [
        (
            "player.seek",
            json!({ "at": "-1s" }),
            language::VALUE_OUT_OF_RANGE,
        ),
        (
            "player.seek",
            json!({ "at": "soon" }),
            language::VALUE_UNREADABLE,
        ),
        (
            "player.play",
            json!({ "from": "2s", "until": "1s" }),
            language::RANGE_EMPTY,
        ),
        (
            "player.play",
            json!({ "until": "4s", "rate": -1.0 }),
            language::RANGE_EMPTY,
        ),
        ("player.play", json!({ "rate": 0.0 }), reasons::PLAYER_SPEED),
        (
            "player.play",
            json!({ "rate": 60.0 }),
            reasons::PLAYER_SPEED,
        ),
        (
            "player.play",
            json!({ "from": "0s", "rate": -1.0 }),
            reasons::PLAYER_NOTHING_TO_PLAY,
        ),
        (
            "player.play",
            json!({ "from": "8s" }),
            reasons::PLAYER_NOTHING_TO_PLAY,
        ),
        (
            "window.range",
            json!({ "choose": { "span": { "from": "2s", "to": "2s" } } }),
            language::RANGE_EMPTY,
        ),
        (
            "window.range",
            json!({ "choose": { "span": { "from": "2s", "to": "9s" } } }),
            language::VALUE_OUT_OF_RANGE,
        ),
    ] {
        assert_eq!(desk.refused(action, input.clone()), reason, "{input}");
    }
    let told = desk.state();
    assert_eq!(
        (told.player.at.as_str(), told.player.is_playing),
        ("3s", false)
    );
    assert_eq!(told.range, None);
    // В самом конце без условий играют с начала, как по пробелу.
    desk.done("player.seek", json!({ "at": "8s" }));
    desk.done("player.play", json!({}));
    assert!(desk.state().player.is_playing);
    assert!(desk.app().state.player.playhead() < seconds(4.0));
}

/// Звук вывести некуда — показ идёт, и об этом сказано. А не стало самого проигрывателя — отказ, а не тишина.
#[test]
fn a_missing_device_is_told() {
    let mut desk = Desk::new();
    let device = desk.app().fake_playback().clone();
    device.state().device_error = Some("no card".to_owned());
    desk.done("player.play", json!({}));
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.sound), (true, PlayerSound::NoDevice));
    device.state().device_error = None;
    desk.window().settle();
    assert_eq!(desk.state().player.sound, PlayerSound::Heard);
    desk.done("player.play", json!({ "rate": 8.0 }));
    assert_eq!(desk.state().player.sound, PlayerSound::TooFast);
    desk.done("player.pause", json!({}));

    desk.app().playback.shutdown();
    for (action, input) in [
        ("player.play", json!({})),
        ("player.pause", json!({})),
        ("player.seek", json!({ "at": "1s" })),
    ] {
        assert_eq!(desk.refused(action, input), reasons::PLAYER_NO_DEVICE);
    }
}

/// Пустой монтаж: играть нечего, а остановить и встать в начало можно.
#[test]
fn an_empty_montage_has_nothing_to_play() {
    let mut desk = Desk::new();
    desk.window().press(Modifiers::CTRL, Key::A);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.count(TrackKind::Video), 0);
    let refused = desk.refused("player.play", json!({}));
    assert_eq!(refused, reasons::PLAYER_NOTHING_TO_PLAY);
    desk.done("player.pause", json!({}));
    desk.done("player.seek", json!({ "at": "0s" }));
}

/// Окно, где услышаны две фразы: 1–3 и 5–7 секунды. Между ними пауза в две секунды.
fn hearing() -> (Desk, FakeSpeech) {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    say(&speech, &[("раз два", 1.0), ("три пять", 5.0)]);
    speech.state().progress = Some(SpeechProgress::Ready);
    window.settle();
    (Desk::around(window), speech)
}

/// Проба без пауз идёт по просьбе так же, как по кнопке, и документа не меняет. Любая другая просьба к показу её кончает.
#[test]
fn a_program_listens_without_gaps() {
    let (mut desk, _) = hearing();
    let revision = desk.app().controller.revision();
    desk.done("player.seek", json!({ "at": "2s" }));
    desk.done("player.listen_without_gaps", json!({}));
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.is_without_gaps), (true, true));
    // Повтор не начинает заново.
    let plays = desk.app().fake_playback().state().plays;
    desk.done("player.listen_without_gaps", json!({}));
    assert_eq!(desk.app().fake_playback().state().plays, plays);
    for _ in 0..200 {
        let at = desk.app().state.player.playhead().as_secs_f64();
        assert!(!(3.3..4.7).contains(&at), "паузу не перескочили: {at}");
        if at > 5.2 {
            break;
        }
        desk.window().harness.step();
    }
    desk.done("player.pause", json!({}));
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.is_without_gaps), (false, false));
    assert_eq!(desk.app().controller.revision(), revision);
}

/// Слова выбирают по времени. Их текст виден только тому, кому открыты тексты, а Delete человека они не достаются.
#[test]
fn words_are_chosen_by_time_and_told_by_right() {
    let (mut desk, _) = hearing();
    // Библиотека спрятана, и открыта в ней другая вкладка: выбранное всё равно окажется на виду.
    let context = desk.window().harness.ctx.clone();
    desk.app().state.library.select_tab(LibraryTab::Media);
    let hide = WorkspaceAction::TogglePanel(PanelId::Library);
    desk.app()
        .apply_setting(SettingsAction::Workspace(hide), &context);
    desk.window().settle();
    let span = json!({ "choose": { "words": { "from": "1s", "to": "7s" } } });
    desk.done("window.select", span);
    let app = desk.app();
    assert!(app.workspace.settings().panel_visible(PanelId::Library));
    assert_eq!(app.state.library.tab, LibraryTab::Subtitles);
    let words = desk.state().chosen.words.unwrap();
    assert_eq!(words.text.as_deref(), Some("раз два три пять"));
    assert_eq!((words.from.as_str(), words.to.as_str()), ("1s", "7s"));
    let watcher = desk.bench.guest("Watcher", vec![grant(Right::ReadProject)]);
    let seen = watcher.window().unwrap().chosen.words.unwrap();
    assert_eq!((seen.text, seen.from.as_str()), (None, "1s"));
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.window().spans(TrackKind::Video), [(0.0, 8.0)]);

    let silence = json!({ "choose": { "words": { "from": "3.5s", "to": "4s" } } });
    assert_eq!(
        desk.refused("window.select", silence),
        reasons::SPEECH_NO_WORDS
    );
}

/// Речь ещё не слушали: ни слов, ни пауз, и слушать её чужая просьба сама не начинает.
#[test]
fn unheard_speech_is_refused() {
    let mut desk = Desk::new();
    let speech = desk.app().fake_speech.clone();
    let refused = desk.refused("player.listen_without_gaps", json!({}));
    assert_eq!(refused, reasons::SPEECH_NOT_HEARD);
    let words = json!({ "choose": { "words": { "from": "1s", "to": "2s" } } });
    assert_eq!(
        desk.refused("window.select", words),
        reasons::SPEECH_NOT_HEARD
    );
    let orders = speech.state();
    let is_listening = |order: &crate::engine::speech::fake::Wanted| {
        order.reach == media_engine::transcript::Reach::Everything
    };
    assert!(!orders.wanted.iter().any(is_listening));
}
