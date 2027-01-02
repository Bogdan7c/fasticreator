//! Паузы и запинки в окне: найти, послушать без правки, вырезать разом и вернуть.
use super::*;
use crate::preferences::touched::Touched;
use crate::{
    app::{
        asleep::OnDemand,
        editing_tests::{Window, seconds},
        sound_tests::add_sound,
        transcript_tests::{say, window},
    },
    editor::EditorAction,
    engine::speech::fake::FakeSpeech,
    model::project::{Project, TrackKind, TrackState},
    state::player::TransportAction as Action,
};
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    test_support::spoken,
    time::{MediaRange, MediaTime},
    transcript::{Reach, SpeechProgress, Spoken, Transcripts},
};
use model_store::Presence;

/// Окно, где услышаны две фразы: 1–3 и 5–7 секунды. Между ними пауза в две секунды.
fn heard() -> (Window, FakeSpeech) {
    let (mut window, speech, _) = window(Presence::Ready);
    window.click("Transcribe");
    say(&speech, &[("раз два", 1.0), ("три пять", 5.0)]);
    speech.state().progress = Some(SpeechProgress::Ready);
    waits_for_the_rest(&mut window);
    (window, speech)
}

/// Служба узнаёт о правке не в тот же миг: ждут, пока она скажет, что расслышала всё нынешнее.
fn waits_for_the_rest(window: &mut Window) {
    window.wait_until("всё расслышано", |window| {
        let app = window.app();
        app.transcript.has_heard(&app.controller)
    });
    window.settle();
}

fn is_shown(window: &Window, text: &str) -> bool {
    let mut found = window.harness.query_all_by_label_contains(text);
    found.next().is_some()
}

fn is_enabled(window: &Window, label: &str) -> bool {
    // Выключенная кнопка называет ещё и причину.
    assert!(is_shown(window, label), "кнопки {label} нет");
    window.harness.query_by_label(label).is_some()
}

fn video(window: &mut Window) -> Vec<(f64, f64)> {
    let spans = window.spans(TrackKind::Video).into_iter();
    let round = |time: f64| (time * 1000.0).round() / 1000.0;
    spans
        .map(|(start, end)| (round(start), round(end)))
        .collect()
}

/// Сколько секунд длится монтаж, который сейчас у проигрывателя.
fn played(window: &mut Window) -> f64 {
    let player = window.app().fake_playback();
    let duration = player.state().timeline.duration;
    (duration.as_secs_f64() * 1000.0).round() / 1000.0
}

fn playhead(window: &mut Window) -> f64 {
    window.app().state.player.playhead().as_secs_f64()
}

/// Весь путь: нашли, послушали, вырезали разом, вернули отменой и щелчком по отметке.
#[test]
fn a_pause_is_heard_shortened_and_returned() {
    let (mut window, _) = heard();
    let music = add_sound(&mut window, "/media/song.mp3");
    waits_for_the_rest(&mut window);
    let music_ends = |window: &mut Window| {
        let track = window.app().document().track(music).unwrap();
        track.clips().last().unwrap().end()
    };
    let end = music_ends(&mut window);
    assert!(!is_shown(&window, "Pause 2.0 s"), "инструмент закрыт");
    window.click("Pauses");
    assert!(is_shown(&window, "Pause 2.0 s"));
    assert!(is_shown(&window, "1 place · −1.7 s"));

    let revision = window.app().controller.revision();
    window
        .app()
        .apply_transport_action(Action::Seek(seconds(2.0)));
    let whole = played(&mut window);
    window.click("Listen");
    assert!(window.app().state.player.is_playing());
    // Музыка звучит целой, поэтому монтаж кончается там же, где кончалась она.
    assert_eq!(played(&mut window), whole);
    let mut places = Vec::new();
    while playhead(&mut window) < 5.5 {
        places.push(playhead(&mut window));
        window.harness.step();
        assert!(places.len() < 40, "плейхед стоит: {places:?}");
    }
    let inside = places.iter().filter(|at| (3.2..4.8).contains(*at));
    assert_eq!(inside.count(), 0, "паузу перескочили: {places:?}");
    assert_eq!(window.app().controller.revision(), revision);
    assert_eq!(video(&mut window), [(0.0, 8.0)]);
    window.click("Stop");
    assert!(!window.app().state.player.is_playing());
    assert!(playhead(&mut window) >= 5.5);
    assert!(is_shown(&window, "Listen"));

    window.click("Shorten");
    assert_eq!(video(&mut window), [(0.0, 3.167), (3.167, 6.333)]);
    assert_eq!(music_ends(&mut window), end);
    assert!(is_shown(
        &window,
        "Shortened 1 place: the video is 1.7 s shorter."
    ));
    waits_for_the_rest(&mut window);
    assert!(!is_shown(&window, "Pause 0"), "второй раз не предлагают");
    assert!(is_shown(&window, "Removed 1.7 s"));
    assert!(!is_enabled(&window, "Shorten"));

    window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(video(&mut window), [(0.0, 8.0)]);
    waits_for_the_rest(&mut window);
    window.click("Shorten");
    waits_for_the_rest(&mut window);
    window.click("Removed 1.7 s");
    assert_eq!(video(&mut window), [(0.0, 8.0)]);
    waits_for_the_rest(&mut window);
    assert!(is_shown(&window, "Pause 2.0 s"));
}

/// Пробный монтаж заканчивается сам: доиграл, остановили пробелом, перемотали, изменили монтаж.
#[test]
fn listening_ends_by_itself() {
    let (mut window, _) = heard();
    window.click("Pauses");
    let listen = |window: &mut Window| {
        window.click("Listen");
        assert_eq!(played(window), 6.333);
        assert!(window.app().state.player.is_playing());
    };
    let is_over = |window: &mut Window| {
        window.settle();
        assert_eq!(played(window), 8.0);
        assert!(!window.app().state.player.is_playing());
        assert!(is_shown(window, "Listen"));
    };
    listen(&mut window);
    for _ in 0..40 {
        window.harness.step();
    }
    is_over(&mut window);
    assert_eq!(playhead(&mut window), 8.0);

    // Плейхед в конце: слушают с начала изменений, за секунду до паузы.
    window.click("Listen");
    assert!((2.0..3.2).contains(&playhead(&mut window)));
    window.press(Modifiers::NONE, Key::Space);
    is_over(&mut window);

    listen(&mut window);
    window
        .app()
        .apply_transport_action(Action::Seek(seconds(6.0)));
    is_over(&mut window);
    assert_eq!(playhead(&mut window), 6.0);

    window
        .app()
        .apply_transport_action(Action::Seek(seconds(1.0)));
    listen(&mut window);
    let track = window.app().document().tracks()[0].id();
    let mute = EditorCommand::SetTrackState {
        track,
        state: TrackState::Muted(true),
    };
    window
        .app()
        .apply_actions(vec![EditorAction::Command(mute)]);
    is_over(&mut window);

    waits_for_the_rest(&mut window);
    listen(&mut window);
    window.click("Done");
    window.settle();
    assert_eq!(played(&mut window), 8.0);
    assert!(!is_shown(&window, "Pause 2.0 s"));
}

/// Отметку сняли: место не трогают. Во время прослушивания это слышно сразу.
#[test]
fn a_place_can_be_kept() {
    let (mut window, _) = heard();
    window.click("Pauses");
    window.click("Listen");
    window.click("Pause 2.0 s");
    window.settle();
    assert_eq!(played(&mut window), 8.0, "укорачивать больше нечего");
    assert!(is_shown(&window, "Nothing to shorten"));
    assert!(!is_enabled(&window, "Shorten"));
    window.click("Pause 2.0 s");
    assert!(is_enabled(&window, "Shorten"));
    // Плейхед встал за секунду до паузы: пробел даёт её услышать.
    assert!((2.0..2.3).contains(&playhead(&mut window)));
}

/// Правила меняют на ходу, и они переживают перезапуск.
#[test]
fn rules_apply_at_once_and_are_remembered() {
    let (mut window, _) = heard();
    window.click("Pauses");
    window.click("Listen");
    let shown = window.app().workspace.settings().gaps.rules();
    let mut rules = shown;
    rules.leave = seconds(1.0);
    window.app().apply_gaps_action(GapsAction::SetRules(
        Touched::between(shown, rules).unwrap(),
    ));
    window.settle();
    assert_eq!(played(&mut window), 7.0);
    assert!(window.app().state.player.is_playing());
    let settings = window.app().workspace.settings().clone();
    let text = toml::to_string(&settings).unwrap();
    let read: crate::workspace::settings::WorkspaceSettings = toml::from_str(&text).unwrap();
    assert_eq!(read.gaps.rules(), rules);
}

#[test]
fn hesitations_are_found_when_asked() {
    let (mut window, speech) = heard();
    let hum = |start, end| {
        let at = MediaTime::from_secs_f64;
        MediaRange::new(at(start), at(end))
    };
    let first = Spoken {
        hums: Some(vec![hum(3.5, 4.5)]),
        ..spoken("раз два", 1.0, 2.0)
    };
    let file = (
        "/tmp/talk.mp4".into(),
        vec![first, spoken("три пять", 5.0, 2.0)],
    );
    speech.state().transcripts = Transcripts::from_iter([file]);
    window.settle();
    window.click("Pauses");
    // Запинка делит паузу на две короткие.
    assert!(is_shown(&window, "Nothing to shorten"));
    window.click("Hesitations (experimental)");
    assert!(is_shown(&window, "Hesitation 1.0 s"));
    assert!(is_shown(&window, "1 place · −1.5 s"));
    window.click("Shorten");
    assert_eq!(video(&mut window), [(0.0, 3.267), (3.267, 6.5)]);
}

/// Клип сдвигают по его же файлу: звучит уже другое место.
fn trim_the_voice(app: &mut EditorApp) {
    let clip = app
        .document()
        .clips_everywhere()
        .find(|clip| clip.stream() == crate::model::media::MediaKind::Audio);
    let clip = clip.unwrap().id();
    app.changed_by(EditorCommand::TrimClip {
        clip,
        edge: crate::model::project::ClipEdge::End,
        at: seconds(6.0),
    });
}

/// Монтаж удлинили, а служба об этом ещё не знает: диск задумался. Новое место не выдают за тишину и не вырезают, пока его не расслышат.
#[test]
fn a_fresh_edit_waits_until_it_is_heard() {
    let (mut window, speech) = heard();
    window.click("Pauses");
    assert!(is_enabled(&window, "Shorten"));
    speech.state().is_stuck = true;
    let revision = {
        let app = window.app();
        trim_the_voice(app);
        // Кнопку показали до правки, а нажали после.
        app.apply_gaps_action(GapsAction::Shorten);
        assert_eq!(
            app.state.last_notice.as_deref(),
            Some(notices::STILL_LISTENING)
        );
        app.controller.revision()
    };
    window.settle();
    assert!(!is_enabled(&window, "Shorten"));
    assert_eq!(window.app().controller.revision(), revision);
    speech.state().is_stuck = false;
    waits_for_the_rest(&mut window);
    assert!(is_enabled(&window, "Shorten"));
}

/// Пока правку не расслышали, пауз нет. Окно тем временем уснуло, и вернуть их на экран должна служба: сам человек к нему уже не прикоснётся.
#[test]
fn an_edit_heard_at_last_wakes_the_window() {
    let (mut window, speech) = heard();
    window.click("Pauses");
    speech.state().is_stuck = true;
    trim_the_voice(window.app());
    window.settle();
    let is_found = |app: &EditorApp| !app.gaps.found.open.is_empty();
    let context = window.harness.ctx.clone();
    let lived = context.input(|input| input.time);
    let app = window.app();
    let mut frames = OnDemand::of(&context, app, lived);
    frames.rest(app);
    assert!(!is_found(app));
    speech.state().is_stuck = false;
    while !is_found(app) {
        frames.next(app, "пауз после правки");
    }
    frames.rest(app);
}

/// Нерасслышанное не выдаётся за паузу, а гигабайты без просьбы не качаются.
#[test]
fn unheard_speech_is_not_a_pause() {
    let (mut window, speech, models) = window(Presence::Ready);
    say(&speech, &[("раз два", 1.0), ("три пять", 5.0)]);
    window.settle();
    let reach = |speech: &FakeSpeech| speech.state().wanted.last().unwrap().reach;
    assert_eq!(reach(&speech), Reach::Stored);
    window.click("Pauses");
    window.wait_until("остальное дослушивается", |_| {
        reach(&speech) == Reach::Everything
    });
    speech.state().progress = Some(SpeechProgress::Working(0.5));
    window.settle();
    assert!(!is_shown(&window, "Pause 2.0 s"));
    assert!(!is_enabled(&window, "Listen"));
    speech.state().progress = Some(SpeechProgress::Ready);
    waits_for_the_rest(&mut window);
    assert!(is_shown(&window, "Pause 2.0 s"));

    let (mut window, speech, absent) = super::super::transcript_tests::window(Presence::Absent);
    say(&speech, &[("раз два", 1.0), ("три пять", 5.0)]);
    window.settle();
    window.click("Pauses");
    assert_eq!(reach(&speech), Reach::Stored);
    assert!(absent.started().is_empty() && models.started().is_empty());
}

#[test]
fn another_project_forgets_everything() {
    let (mut window, _) = heard();
    window.click("Pauses");
    window.click("Pause 2.0 s");
    let origin = crate::editor::DocumentOrigin::New;
    window
        .app()
        .replace_document(Project::new(Default::default()), origin);
    window.settle();
    assert!(window.app().state.transcript.gaps.is_none());
    assert!(window.app().gaps.skipped.is_empty());
}
