//! Плеер глазами пользователя: команды панелей, кадр в превью и подписи.
use super::*;
use crate::effect_trial::{EffectTrials, fake::FakeJudge};
use crate::engine::{
    fake::FakePlayback, shelves::Shelves, veil_making::fake::FakeVeilMaking,
    voice_cleaning::fake::FakeVoiceCleaning,
};
use crate::test_support::DirectEdits;
use crate::{
    app::tests::{raw_input, run_frame},
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    engine::playback::{EnginePlayback, PlaybackDevice},
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipFades, ClipSpec, LinkPolicy, MediaPlace, NewTrackPlace, Speed},
        time::TimeRange,
    },
    state::player::TransportAction as Action,
};
use media_engine::test_support::{assert_color, counter, counter_gray, gpu, media, read_texture};
use std::time::{Duration, Instant};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Приложение с управляемым проигрывателем, уже показавшее первый кадр.
fn demo_app() -> (EditorApp, egui::Context) {
    let mut app = EditorApp::for_tests(AppConfig::default());
    let context = egui::Context::default();
    run_frame(&context, &mut app, Vec::new(), 0.0);
    (app, context)
}

#[test]
fn play_moves_the_playhead_and_pause_keeps_it() {
    let (mut app, context) = demo_app();
    app.apply_transport_action(Action::TogglePlayback);
    run_frame(&context, &mut app, Vec::new(), 1.0);
    assert!(app.state.player.is_playing());
    assert_eq!(app.state.player.playhead(), seconds(1.0));
    assert_eq!(app.frames.current().unwrap().at(), seconds(1.0));
    app.apply_transport_action(Action::TogglePlayback);
    run_frame(&context, &mut app, Vec::new(), 2.0);
    assert!(!app.state.player.is_playing());
    assert_eq!(app.state.player.playhead(), seconds(1.0));
}

/// Пустить дважды — не то же, что нажать пробел дважды: играющее играет дальше, без новой подготовки, а стоящее стоит.
#[test]
fn to_play_and_to_pause_are_harmless_to_repeat() {
    let (mut app, context) = demo_app();
    let play = Action::Play(PlayOrder::FROM_HERE);
    app.apply_transport_action(play);
    run_frame(&context, &mut app, Vec::new(), 1.0);
    app.apply_transport_action(play);
    run_frame(&context, &mut app, Vec::new(), 2.0);
    assert_eq!(app.state.player.playhead(), seconds(2.0));
    let (plays, seeks) = {
        let player = app.fake_playback().state();
        (player.plays, player.seeks)
    };
    assert_eq!((plays, seeks), (1, 0), "показ пустили заново");
    for _ in 0..2 {
        app.apply_transport_action(Action::Pause);
        run_frame(&context, &mut app, Vec::new(), 3.0);
        assert!(!app.state.player.is_playing());
        assert_eq!(app.state.player.playhead(), seconds(2.0));
    }
    // Пауза ничего не помнит: пустили снова — играет до конца монтажа, а не до прежнего места.
    app.apply_transport_action(play);
    run_frame(&context, &mut app, Vec::new(), 4.0);
    assert!(app.state.player.is_playing());
}

/// Названное место, скорость и остановка действуют вместе, в обе стороны.
#[test]
fn playback_runs_from_a_place_to_a_place_at_a_speed() {
    let (mut app, context) = demo_app();
    let order = |from, until, rate| {
        Action::Play(PlayOrder {
            from: Some(seconds(from)),
            until: Some(seconds(until)),
            rate: PlayRate::new(rate),
        })
    };
    app.apply_transport_action(order(1.0, 3.0, 2.0));
    run_frame(&context, &mut app, Vec::new(), 0.5);
    assert_eq!(app.state.player.playhead(), seconds(2.0));
    run_frame(&context, &mut app, Vec::new(), 5.0);
    assert_eq!(app.state.player.playhead(), seconds(3.0));
    assert!(!app.state.player.is_playing());
    app.apply_transport_action(order(3.0, 1.0, -1.0));
    run_frame(&context, &mut app, Vec::new(), 6.0);
    assert_eq!(app.state.player.playhead(), seconds(2.0));
    run_frame(&context, &mut app, Vec::new(), 9.0);
    assert_eq!(app.state.player.playhead(), seconds(1.0));
    assert!(!app.state.player.is_playing());
}

#[test]
fn repeated_shuttle_doubles_and_the_other_side_starts_over() {
    let (mut app, _) = demo_app();
    let rate = |app: &EditorApp| app.fake_playback().state().rate;
    for expected in [1.0, 2.0, 4.0, 8.0, 8.0] {
        app.apply_transport_action(Action::Shuttle(ShuttleDirection::Forward));
        assert_eq!(rate(&app), expected);
    }
    app.apply_transport_action(Action::Shuttle(ShuttleDirection::Backward));
    assert_eq!(rate(&app), -1.0);
    app.apply_transport_action(Action::Shuttle(ShuttleDirection::Stop));
    assert!(!app.state.player.is_playing());
    // Обычный запуск после перемотки идёт с обычной скоростью.
    app.apply_transport_action(Action::TogglePlayback);
    assert_eq!(rate(&app), 1.0);
}

#[test]
fn letter_keys_drive_the_shuttle_and_the_player_names_the_speed() {
    let (mut app, context) = demo_app();
    app.state
        .activate_input_zone(crate::state::EditorInputZone::Timeline);
    // Клавишу отпускают: удержание — это одно нажатие, а не разгон.
    let tap = |key| {
        [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        })
    };
    run_frame(&context, &mut app, tap(egui::Key::L).to_vec(), 0.1);
    assert_eq!(app.fake_playback().state().rate, 1.0);
    run_frame(&context, &mut app, tap(egui::Key::L).to_vec(), 0.2);
    assert_eq!(app.fake_playback().state().rate, 2.0);
    run_frame(&context, &mut app, tap(egui::Key::J).to_vec(), 0.3);
    assert_eq!(app.fake_playback().state().rate, -1.0);
    run_frame(&context, &mut app, tap(egui::Key::K).to_vec(), 0.4);
    assert!(!app.state.player.is_playing());
}

#[test]
fn playback_started_at_the_very_end_begins_from_the_start() {
    let (mut app, context) = demo_app();
    app.state
        .activate_input_zone(crate::state::EditorInputZone::Timeline);
    let press = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    run_frame(&context, &mut app, vec![press(egui::Key::End)], 0.1);
    assert_eq!(
        app.state.player.playhead(),
        app.document().content_duration()
    );
    run_frame(&context, &mut app, vec![press(egui::Key::Space)], 0.2);
    assert!(app.state.player.is_playing());
    assert_eq!(app.state.player.playhead(), Time::ZERO);
    run_frame(&context, &mut app, Vec::new(), 1.2);
    assert!(app.state.player.playhead() > Time::ZERO);
    run_frame(&context, &mut app, vec![press(egui::Key::Home)], 1.3);
    assert!(!app.state.player.is_playing());
    assert_eq!(app.state.player.playhead(), Time::ZERO);
}

#[test]
fn frame_steps_land_on_frame_boundaries() {
    let (mut app, _) = demo_app();
    let frame = app.document().settings().frame_rate().frame_duration();
    app.apply_transport_action(Action::Seek(Time::from_ticks(frame.ticks() * 10 + 7)));
    app.apply_transport_action(Action::StepFrames(1));
    assert_eq!(
        app.state.player.playhead(),
        Time::from_ticks(frame.ticks() * 11)
    );
    app.apply_transport_action(Action::StepFrames(-100));
    assert_eq!(app.state.player.playhead(), Time::ZERO);
}

#[test]
fn edits_update_the_montage_without_stopping_and_marks_do_not_touch_it() {
    let (mut app, context) = demo_app();
    app.apply_transport_action(Action::TogglePlayback);
    let updated = app.fake_playback().state().updated;
    app.apply_actions(vec![EditorAction::Command(EditorCommand::AddMarker {
        at: seconds(1.0),
    })]);
    run_frame(&context, &mut app, Vec::new(), 0.5);
    assert_eq!(app.fake_playback().state().updated, updated);
    let clip = app.document().tracks()[2].clips()[0].id();
    app.apply_actions(vec![EditorAction::Command(EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: crate::model::project::GapPolicy::Keep,
        links: crate::model::project::LinkPolicy::IgnoreLinks,
    })]);
    run_frame(&context, &mut app, Vec::new(), 1.0);
    assert_eq!(app.fake_playback().state().updated, updated + 1);
    assert_eq!(app.fake_playback().state().opened, 1);
    assert!(app.state.player.is_playing());
}

#[test]
fn idle_window_does_not_repaint_or_resend_the_montage() {
    let (mut app, context) = demo_app();
    for step in 1..20 {
        run_frame(&context, &mut app, Vec::new(), f64::from(step));
    }
    let shown = app.frames.shown_frames();
    let updated = app.fake_playback().state().updated;
    let output = context.run_ui(raw_input(Vec::new(), 30.0), |ui| app.compose(ui));
    assert_eq!(app.frames.shown_frames(), shown);
    assert_eq!(app.fake_playback().state().updated, updated);
    assert_eq!(
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay,
        Duration::MAX
    );
}

#[test]
fn late_frame_is_awaited_and_then_shown() {
    let (mut app, context) = demo_app();
    app.fake_playback().state().delivers_frames = false;
    app.apply_transport_action(Action::Seek(seconds(3.0)));
    run_frame(&context, &mut app, Vec::new(), 0.1);
    assert!(app.playback.awaits_frame());
    assert_ne!(app.state.player.preview_status(), PreviewStatus::Ready);
    app.fake_playback().state().delivers_frames = true;
    run_frame(&context, &mut app, Vec::new(), 0.2);
    assert!(!app.playback.awaits_frame());
    assert_eq!(app.state.player.preview_status(), PreviewStatus::Ready);
    assert_eq!(app.frames.current().unwrap().at(), seconds(3.0));
}

#[test]
fn a_failure_is_explained_once() {
    let (mut app, context) = demo_app();
    app.fake_playback().state().device_error = Some("нет устройства".into());
    run_frame(&context, &mut app, Vec::new(), 0.1);
    let notice = app.state.last_notice.clone().unwrap();
    assert!(notice.contains("sound"), "{notice}");
    app.state.notify("другое сообщение");
    run_frame(&context, &mut app, Vec::new(), 0.2);
    assert_eq!(app.state.last_notice.as_deref(), Some("другое сообщение"));
}

/// Наушники вынули, вернули и вынули снова: человек узнаёт об обоих разах.
#[test]
fn a_sound_card_lost_again_is_explained_again() {
    let (mut app, context) = demo_app();
    for (start, reason) in [(0.1, "нет устройства"), (0.4, "нет устройства")]
    {
        app.fake_playback().state().device_error = Some(reason.into());
        run_frame(&context, &mut app, Vec::new(), start);
        let notice = app.state.last_notice.clone().unwrap();
        assert!(notice.contains("sound"), "{start}: {notice}");
        app.fake_playback().state().device_error = None;
        app.state.notify("другое сообщение");
        run_frame(&context, &mut app, Vec::new(), start + 0.1);
        assert_eq!(app.state.last_notice.as_deref(), Some("другое сообщение"));
    }
}

#[test]
fn preview_quality_and_canvas_reach_the_engine() {
    use crate::model::{settings::FrameAspectPreset, window_view::PreviewQuality};
    use crate::ui::preview::PreviewAction;
    let (mut app, context) = demo_app();
    let actions = vec![
        PreviewAction::SetPreviewQuality(PreviewQuality::Draft),
        PreviewAction::SetFrameAspect(FrameAspectPreset::Portrait),
    ];
    app.apply_preview_actions(actions, &context);
    run_frame(&context, &mut app, Vec::new(), 0.1);
    let canvas = FrameAspectPreset::Portrait.frame_size();
    let expected = PreviewQuality::Draft.frame_size(canvas);
    let state = app.fake_playback().state();
    assert_eq!(state.timeline.canvas.height, canvas.height());
    assert_eq!(state.output.height, expected.height());
}

#[test]
fn mute_button_silences_the_player() {
    let (mut app, _) = demo_app();
    app.apply_transport_action(Action::ToggleAudioMonitoring);
    assert!(app.fake_playback().state().muted);
    app.apply_transport_action(Action::ToggleAudioMonitoring);
    assert!(!app.fake_playback().state().muted);
}

/// Мост с настоящим движком: документ → декодер → кадр в видеопамяти.
struct RealPlayback {
    bridge: PlaybackBridge,
    player: PlayerState,
    project: Project,
}

impl RealPlayback {
    fn new(project: Project) -> Self {
        let device = EnginePlayback::new(gpu(), Arc::new(|| {})).unwrap();
        Self::on(Box::new(device), project)
    }

    fn on(device: Box<dyn PlaybackDevice>, project: Project) -> Self {
        let mut playback = Self {
            bridge: PlaybackBridge::new(
                device,
                Box::new(FakeVoiceCleaning::default()),
                Box::new(FakeVeilMaking::default()),
                Box::new(crate::engine::cutout_making::fake::FakeCutoutMaking::default()),
                Box::new(crate::engine::steady_making::fake::FakeSteadyMaking::default()),
                Shelves::within("/nonexistent"),
                EffectTrials::start(Box::new(FakeJudge::default()), Arc::new(|| {})).unwrap(),
            ),
            player: PlayerState::default(),
            project,
        };
        playback.bridge.sync(
            Known {
                seen: &playback.project,
                shows: Shows::Document,
                version: SeenVersion::default(),
                revision: crate::editor::DocumentRevision::INITIAL,
                stored: &playback.project,
                knowledge: &Knowledge::default(),
            },
            &[],
            Shown::default(),
            &mut SoundKeeper::default(),
            &mut playback.player,
        );
        // Проверки не должны звучать из колонок.
        playback.transport(Action::ToggleAudioMonitoring);
        playback
    }

    fn transport(&mut self, action: Action) {
        self.bridge.transport(action, &mut self.player);
    }

    /// Ждёт кадр, для которого выполнено условие.
    fn wait_frame(&mut self, accepts: impl Fn(&DeviceFrame) -> bool) -> DeviceFrame {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            self.bridge.observe(&mut self.player);
            if let Some(frame) = self.bridge.arrived.take()
                && accepts(&frame)
            {
                return frame;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("кадр не пришёл");
    }
}

fn project_with(path: &std::path::Path, streams: MediaStreams, length: f64) -> Project {
    let mut project = Project::new(Default::default());
    let spec =
        MediaSourceSpec::new("file", streams, seconds(length)).with_path(path.to_str().unwrap());
    let source = project.add_source(spec).unwrap();
    let clip = ClipSpec::media_stream(
        "file",
        source,
        streams.primary(),
        TimeRange::new(Time::ZERO, seconds(length)).unwrap(),
        Time::ZERO,
        Speed::NORMAL,
    );
    project
        .insert_media(clip, MediaPlace::NewTrack(NewTrackPlace::Bottom))
        .unwrap();
    project
}

/// Переключатель понимает сам мост, кто бы его ни звал: стоящее пускает, играющее останавливает. Видеокарта для этого не нужна.
#[test]
fn the_bridge_itself_understands_the_toggle() {
    let device = FakePlayback::default();
    let video = MediaStreams::only(MediaKind::Video);
    let path = std::path::Path::new("/nonexistent.mp4");
    let mut playback = RealPlayback::on(Box::new(device.clone()), project_with(path, video, 6.0));
    for (is_playing, plays) in [(true, 1), (false, 1), (true, 2)] {
        playback.transport(Action::TogglePlayback);
        assert_eq!(playback.player.is_playing(), is_playing, "{plays}");
        assert_eq!(device.state().plays, plays);
    }
}

#[test]
fn silent_video_plays_from_the_document_to_video_memory() {
    let video = MediaStreams::only(MediaKind::Video);
    let mut playback = RealPlayback::new(project_with(&counter(), video, 6.0));
    playback.transport(Action::Seek(seconds(1.0)));
    let frame = playback.wait_frame(|frame| frame.at == to_media_time(seconds(1.0)));
    assert!(frame.issues.is_empty(), "{:?}", frame.issues);
    let crate::media::FramePicture::Gpu(texture) = &frame.picture else {
        panic!("кадр обязан оставаться в видеопамяти");
    };
    let gray = counter_gray(30).round() as u8;
    assert_color(read_texture(texture).at(0.5, 0.5), [gray; 3]);
    playback.transport(Action::TogglePlayback);
    playback.wait_frame(|frame| frame.at > to_media_time(seconds(1.3)));
    assert!(playback.player.is_playing());
    assert!(playback.bridge.unreported.is_empty());
}

#[test]
fn audio_file_plays_without_a_picture_and_without_errors() {
    let tone = media(
        "tone.wav",
        "-f lavfi -i sine=frequency=300:sample_rate=44100:duration=3",
    );
    let audio = MediaStreams::only(MediaKind::Audio);
    let mut playback = RealPlayback::new(project_with(&tone, audio, 3.0));
    playback.transport(Action::TogglePlayback);
    let deadline = Instant::now() + Duration::from_secs(10);
    while playback.player.playhead() < seconds(0.5) || playback.player.levels().output[0] == 0.0 {
        assert!(Instant::now() < deadline, "звук не пошёл");
        playback.bridge.observe(&mut playback.player);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(playback.bridge.unreported.is_empty());
}

/// Пишет проект из настоящих файлов для живого запуска приложения:
/// `cargo test -p fasticreator write_live_project -- --ignored`, путь — в `FASTICREATOR_LIVE_PROJECT`.
#[test]
#[ignore = "готовит файл для ручного запуска"]
fn write_live_project() {
    let target = std::env::var("FASTICREATOR_LIVE_PROJECT").unwrap();
    let speech = media(
        "live.mp4",
        "-f lavfi -i testsrc2=s=1920x1080:r=30:d=20 -f lavfi -i sine=frequency=220:beep_factor=4:d=20 \
-c:v libx264 -pix_fmt yuv420p -preset veryfast -c:a aac",
    );
    let both = MediaStreams {
        video: true,
        audio: true,
    };
    let mut project = project_with(&speech, both, 20.0);
    let silent = project
        .add_source(
            MediaSourceSpec::new(
                "silent.mp4",
                MediaStreams::only(MediaKind::Video),
                seconds(6.0),
            )
            .with_path(counter().to_str().unwrap()),
        )
        .unwrap();
    let after = TimeRange::new(seconds(20.0), seconds(26.0)).unwrap();
    let clip = ClipSpec::media("silent.mp4", silent, after, Time::ZERO, Speed::NORMAL);
    let track = project.tracks()[0].id();
    let counted = project
        .insert_media(clip, MediaPlace::Track(track))
        .unwrap()
        .main
        .clip;
    let speech = project.tracks()[0].clips()[0].id();
    let links = LinkPolicy::PreserveLinks;
    project.set_clips_reversed(&[counted], true, links).unwrap();
    project
        .set_clip_fades(speech, ClipFades::new(seconds(1.0), seconds(1.0)))
        .unwrap();
    project
        .freeze_frame(speech, seconds(8.0), seconds(2.0), links)
        .unwrap();
    let title = ClipSpec::text(
        "Title",
        "Fasticreator",
        TimeRange::new(Time::ZERO, seconds(5.0)).unwrap(),
    );
    project.connect_clip(title).unwrap();
    crate::project_file::save_document(
        &project,
        std::path::Path::new(&target),
        &crate::project_file::AtomicProjectWriter::new(),
    )
    .unwrap();
}

#[path = "client_frame_tests.rs"]
mod client_frame_tests;
