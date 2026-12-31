//! Показ: пустить, остановить, встать на время. Повтор безвреден, а нельзя — сказано почему.
use super::*;
use crate::{
    app::transcript_tests::{say, window},
    engine::speech::fake::FakeSpeech,
    library::CardKey,
    library::LibraryTab,
    model::{
        mask::{MaskOwner, MaskTemplate},
        project::MaskEdit,
        time::TimeRange,
    },
    state::last_choice::LastChoice,
    ui::left_library::GapsAction,
    ui::settings::SettingsAction,
    workspace::{PanelId, WorkspaceAction},
};
use egui::{Key, Modifiers};
use kernel::reasons;
use media_engine::transcript::SpeechProgress;
use model_store::Presence;
use operations::reasons as language;
use protocol::window::{PlayerSound, WindowBusy};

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

/// Медленный ответ не проматывает показ: иначе проверки рядом судили бы о монтаже, который успел доиграть.
#[test]
fn a_slow_answer_does_not_run_the_film_to_its_end() {
    let mut desk = Desk::new();
    desk.done("player.play", json!({}));
    let slow = || std::thread::sleep(Duration::from_millis(300));
    desk.bench.while_it_lives(slow);
    let app = desk.app();
    assert!(app.state.player.is_playing());
    let at = app.state.player.playhead();
    assert!(at < seconds(1.0), "{at:?}");
}

/// Проверка шла дольше самого монтажа, а показ только что пустили: программа видит, что он идёт.
#[test]
fn a_slow_machine_does_not_end_the_film_for_the_program() {
    let mut desk = Desk::new();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(20));
    desk.app().fake_playback().state().epoch = long_ago.unwrap();
    desk.done("player.play", json!({}));
    assert!(desk.state().player.is_playing);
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

/// Монтаж без пауз слушает человек, а программа это видит: место в снимке идёт.
#[test]
fn a_trial_of_the_person_is_told_and_goes_on() {
    let (mut desk, _) = hearing();
    let app = desk.app();
    app.apply_gaps_action(GapsAction::Open);
    desk.window().settle();
    desk.app().apply_gaps_action(GapsAction::Listen);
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

    // Проба — занятие человека: чужая просьба её не кончает.
    desk.app().apply_gaps_action(GapsAction::StopListening);
    desk.window().seek(0.0);
    desk.app().apply_gaps_action(GapsAction::Listen);
    desk.window().settle();
    // Ответа ждут сколько угодно кадров, а проба за это время кончаться не должна.
    desk.app().fake_playback().state().rate = 0.001;
    for (action, input) in [
        ("player.seek", json!({ "at": "1s" })),
        ("player.pause", json!({})),
        ("player.play", json!({ "from": "1s" })),
    ] {
        let refusal = desk.refusal(action, input);
        let reason = Some(reasons::WINDOW_BUSY);
        assert_eq!(refusal.reason.as_deref(), reason, "{action}");
        assert_eq!(refusal.details["doing"], json!("trial"), "{action}");
        let told = desk.state();
        assert_eq!(told.busy, Some(WindowBusy::Trial));
        assert!(told.player.is_playing && told.player.is_without_gaps);
    }
    desk.window().press(Modifiers::NONE, Key::Space);
    desk.done("player.seek", json!({ "at": "1s" }));
}

/// Просьбы к показу двигают плейхед, и только его: выбранное, открытое, прокрутка, вкладки и место — какими их оставил человек.
#[test]
fn playing_changes_nothing_but_time() {
    let mut desk = Desk::new();
    let (first, second) = (desk.video(0), desk.video(1));
    let edit = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::whole_picture(0.5),
    };
    desk.app().state.select_clip(first);
    desk.run(EditorCommand::EditClipMask { clip: first, edit });
    assert!(desk.app().state.mask_tool.is_open());
    let card = desk.app().document().media_sources()[0].id();
    desk.app().state.choose_card(CardKey::Source(card));
    desk.window().settle();
    // Прежнее сообщение гаснет само, по времени.
    desk.app().state.last_notice = None;
    let check = |desk: &mut Desk| {
        let before = everything_but_time(desk.app());
        for (action, input) in [
            ("player.play", json!({})),
            ("player.seek", json!({ "at": "7s" })),
            (
                "player.play",
                json!({ "from": "5s", "until": "6s", "rate": 2.0 }),
            ),
            ("player.pause", json!({})),
        ] {
            desk.done(action, input);
            desk.window().settle();
            let after = everything_but_time(desk.app());
            let lines = before.iter().zip(&after).enumerate();
            let changed: Vec<_> = lines.filter(|(_, (was, is))| was != is).collect();
            assert!(changed.is_empty(), "{action}: {changed:#?}");
            assert_eq!(after.len(), before.len(), "{action}");
        }
        desk.window().seek(0.0);
    };
    check(&mut desk);
    // Отрезок, маркер и клип в другом монтаже — то же самое.
    desk.app().state.mask_tool.close();
    let range = TimeRange::assume(seconds(1.0), seconds(3.0));
    desk.app().state.select_range(range);
    desk.app().state.set_selection(&[first, second], false);
    desk.window().settle();
    check(&mut desk);
}

/// Человек успел уйти в другую ветку, где этих слов нет. Show возвращается туда, где они есть, и выбирает их.
#[test]
fn words_are_found_where_they_stand() {
    let (mut desk, _) = hearing();
    let words = json!({ "words": { "from": "1s", "to": "7s" } });
    desk.point(words, "listen");
    let other = desk.app().controller.make_variant("Try").unwrap();
    assert!(desk.app().show_variant(other));
    let whole = TimeRange::assume(seconds(0.0), seconds(60.0));
    desk.app().state.select_range(whole);
    desk.window().press(Modifiers::NONE, Key::Delete);
    assert_eq!(desk.app().document().clip_count(), 0);
    desk.app().state.timeline.range.clear();
    desk.window().settle();
    desk.window().click("Show");
    let chosen = desk.state().chosen.words.unwrap();
    assert_eq!(chosen.text.as_deref(), Some("раз два три пять"));
}

/// Слова, на которые указали, человек успел вырезать: выбирать нечего, и Show об этом говорит.
#[test]
fn words_cut_meanwhile_are_not_chosen() {
    let (mut desk, _) = hearing();
    let words = json!({ "words": { "from": "5s", "to": "7s" } });
    desk.point(words, "listen");
    let cut = TimeRange::assume(seconds(4.5), seconds(7.5));
    desk.app().state.select_range(cut);
    desk.window().press(Modifiers::NONE, Key::Delete);
    desk.app().state.timeline.range.clear();
    desk.app().state.last_notice = None;
    desk.window().click("Show");
    assert_eq!(desk.state().chosen, Default::default());
    let notice = desk.app().state.last_notice.clone().unwrap_or_default();
    assert!(notice.contains("words"), "промолчали: {notice}");
    assert!(desk.app().state.pointing.is_empty());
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
    assert!(app.workspace.memory().panel_visible(PanelId::Library));
    assert_eq!(app.state.library.tab, LibraryTab::Subtitles);
    // Delete теперь о словах: он вырезает их, а не клип.
    assert_eq!(desk.app().state.last_choice(), LastChoice::Words);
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
