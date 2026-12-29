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
    ] {
        assert_eq!(desk.refused(action, input.clone()), reason, "{input}");
    }
    let told = desk.state();
    assert_eq!(
        (told.player.at.as_str(), told.player.is_playing),
        ("3s", false)
    );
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
    // Пока ждут ответа, показ идёт: места до паузы оставлено с запасом.
    desk.done("player.listen_without_gaps", json!({}));
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.is_without_gaps), (true, true));
    let mut seen = Vec::new();
    for _ in 0..600 {
        let at = desk.app().state.player.playhead().as_secs_f64();
        assert!(!(3.3..4.7).contains(&at), "паузу не перескочили: {at}");
        if at > 5.2 {
            break;
        }
        desk.window().harness.step();
        seen.push(desk.state().player.at);
    }
    seen.dedup();
    assert!(seen.len() >= 3, "место в снимке стоит: {seen:?}");

    // Повтор не начинает заново, а пустая просьба пробы не кончает: она уже играет.
    desk.done("player.seek", json!({ "at": "0s" }));
    desk.done("player.listen_without_gaps", json!({}));
    let plays = desk.app().fake_playback().state().plays;
    desk.done("player.listen_without_gaps", json!({}));
    desk.done("player.play", json!({}));
    assert_eq!(desk.app().fake_playback().state().plays, plays);
    assert!(desk.state().player.is_without_gaps);
    desk.done("player.pause", json!({}));
    let told = desk.state().player;
    assert_eq!((told.is_playing, told.is_without_gaps), (false, false));
    assert_eq!(desk.app().controller.revision(), revision);
}

/// Собрать монтаж без пауз не вышло: просьбе отказано, а показ стоит где стоял и играет что играл.
#[test]
fn a_failed_trial_touches_nothing() {
    let (mut desk, _) = hearing();
    let track = desk.window().clips(TrackKind::Video)[0].id();
    let document = desk.app().document();
    let mut tracks = document.tracks().iter();
    let track = tracks.find(|own| own.clip(track).is_some()).unwrap().id();
    desk.run(EditorCommand::SetTrackState {
        track,
        state: crate::model::project::TrackState::Lock(true),
    });
    desk.done("player.play", json!({ "from": "6s", "until": "7.5s" }));
    let before = desk.state().player;
    let refused = desk.refused("player.listen_without_gaps", json!({}));
    assert_eq!(refused, reasons::SPEECH_NOT_SHORTENED);
    let after = desk.state().player;
    assert!(after.is_playing && !after.is_without_gaps);
    assert_eq!(after.until, before.until);
    assert!(
        desk.app().state.player.playhead() >= seconds(6.0),
        "отмотали"
    );
}

/// На слова указывают по времени. Выбирает их человек, и расшифровка открывается сама. Их текст в снимке виден только тому, кому
/// открыты тексты.
#[test]
fn words_are_pointed_at_by_time_and_told_by_right() {
    let (mut desk, _) = hearing();
    // Библиотека спрятана, и открыта в ней другая вкладка: выбранное всё равно окажется на виду.
    let context = desk.window().harness.ctx.clone();
    desk.app().state.library.select_tab(LibraryTab::Media);
    let hide = WorkspaceAction::TogglePanel(PanelId::Library);
    desk.app()
        .apply_setting(SettingsAction::Workspace(hide), &context);
    desk.window().settle();
    let before = uncounted(desk.state());
    let words = |from: &str, to: &str| json!({ "words": { "from": from, "to": to } });
    desk.point(words("1s", "7s"), "say it slower");
    assert_eq!(uncounted(desk.state()), before);
    assert!(desk.reads("“раз два три пять”: say it slower"));
    assert_eq!(desk.app().state.pointing.spans().count(), 1);

    desk.window().click("Show");
    let app = desk.app();
    assert!(app.workspace.settings().panel_visible(PanelId::Library));
    assert_eq!(app.state.library.tab, LibraryTab::Subtitles);
    let chosen = desk.state().chosen.words.unwrap();
    assert_eq!(chosen.text.as_deref(), Some("раз два три пять"));
    assert_eq!((chosen.from.as_str(), chosen.to.as_str()), ("1s", "7s"));
    let watcher = desk.bench.guest("Watcher", vec![grant(Right::ReadProject)]);
    let seen = watcher.window().unwrap().chosen.words.unwrap();
    assert_eq!((seen.text, seen.from.as_str()), (None, "1s"));

    let silence = json!({ "at": words("3.5s", "4s") });
    let refused = desk.refused("window.point_at", silence);
    assert_eq!(refused, reasons::SPEECH_NO_WORDS);
}

/// Речь ещё не слушали: пауз не найти, и слушать её чужая просьба сама не начинает.
#[test]
fn unheard_speech_is_refused() {
    let mut desk = Desk::new();
    let speech = desk.app().fake_speech.clone();
    let refused = desk.refused("player.listen_without_gaps", json!({}));
    assert_eq!(refused, reasons::SPEECH_NOT_HEARD);
    let orders = speech.state();
    let is_listening = |order: &crate::engine::speech::fake::Wanted| {
        order.reach == media_engine::transcript::Reach::Everything
    };
    assert!(!orders.wanted.iter().any(is_listening));
}
