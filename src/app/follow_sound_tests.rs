//! Движение под звук в живом окне: настоящий файл слушает настоящий движок, а клип прыгает под бит.
use super::{
    creative_tests::cut_video_app,
    editing_tests::{Window, seconds},
    motion_tests::{add, drawn, motions},
};
use crate::test_support::DirectEdits;
use crate::workspace::PitchSettings;
use crate::{
    editor::{DocumentOrigin, EditorCommand},
    engine::provider::{EngineMediaProvider, ProviderSettings},
    media::MediaService,
    model::{
        ear::EarSource,
        ids::{ClipId, TrackId},
        keyframe::StyleParameter,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        motion::{CycleKind, MotionKind, MotionPlace},
        project::{ClipSpec, Project, Speed, TrackKind},
        time::{Time, TimeRange},
    },
};
use egui::{Key, Modifiers, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::test_support::{gpu, media};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Каждую секунду — удар на 55 Гц, а всё остальное время — тихий писк.
fn beats() -> std::path::PathBuf {
    media(
        "beats.wav",
        "-f lavfi -i aevalsrc=if(lt(mod(t\\,1)\\,0.1)\\,0.8*sin(2*PI*55*t)\\,0.2*sin(2*PI*5000*t)):s=48000:d=8",
    )
}

struct Scene {
    window: Window,
    clip: ClipId,
    song: ClipId,
    music: TrackId,
}

/// Видео с нулевой секунды и под ним песня.
fn scene() -> Scene {
    let (app, clips) = cut_video_app();
    let mut project: Project = app.document().clone();
    let path = beats();
    let spec = MediaSourceSpec::new("beats", MediaStreams::only(MediaKind::Audio), seconds(8.0))
        .with_path(path.to_str().unwrap());
    let source = project.add_source(spec).unwrap();
    let music = project.add_track(TrackKind::Audio, "Song");
    let range = TimeRange::new(Time::ZERO, seconds(8.0)).unwrap();
    let audio = MediaKind::Audio;
    let song = ClipSpec::media_stream("beats", source, audio, range, Time::ZERO, Speed::NORMAL);
    let song = project.add_clip(music, song).unwrap();
    let mut window = Window::new();
    let settings = ProviderSettings {
        still_duration: seconds(5.0),
    };
    let provider = EngineMediaProvider::new(gpu(), Arc::new(|| {}), settings).unwrap();
    window.app().media = MediaService::new(Box::new(provider));
    window.app().replace_document(project, DocumentOrigin::New);
    window.app().state.select_clip(clips[0]);
    window.settle();
    Scene {
        window,
        clip: clips[0],
        song,
        music,
    }
}

impl Scene {
    fn follow_sound(&mut self) {
        add(&mut self.window, MotionPlace::During, "Follow sound");
        self.wait_until_heard();
    }

    fn wait_until_heard(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let is_heard = |window: &mut Window| {
            let document = window.app().controller.known();
            document.unheard_sounds(document.knowledge()).is_empty()
        };
        while !is_heard(&mut self.window) {
            assert!(Instant::now() < deadline, "файл так и не прослушан");
            std::thread::sleep(Duration::from_millis(5));
            self.window.harness.step();
        }
        self.window.settle();
    }

    /// Во сколько раз клип крупнее покоя в этот момент.
    fn growth(&mut self, at: f64) -> f64 {
        drawn(&mut self.window, at).scale_x - 1.0
    }

    fn kind(&mut self) -> MotionKind {
        motions(&mut self.window, self.clip)[0].kind().clone()
    }
}

#[test]
fn a_clip_jumps_with_the_bass_of_a_real_file() {
    let mut scene = scene();
    let before = scene.window.app().document().clone();
    scene.follow_sound();
    let ear = scene.kind().ear().cloned().unwrap();
    assert_eq!(
        ear.from,
        EarSource::Track(scene.music),
        "музыка под клипом нашлась сама"
    );
    let on_beat = scene.growth(1.03);
    assert!((0.1..0.16).contains(&on_beat), "{on_beat}");
    assert!(scene.growth(1.6).abs() < 1e-3, "писк бас не двигает");
    assert!(
        scene.growth(0.93).abs() < 1e-3,
        "за два кадра до удара клип стоит"
    );
    // Прослушивание — не правка: один шаг назад убирает само движение.
    scene.window.press(Modifiers::CTRL, Key::Z);
    assert_eq!(scene.window.app().document().tracks(), before.tracks());
    scene
        .window
        .press(Modifiers::CTRL | Modifiers::SHIFT, Key::Z);
    assert!(
        (scene.growth(1.03) - on_beat).abs() < 1e-6,
        "повтор помнит услышанное"
    );
}

/// Проект сохранили и открыли снова: звук прослушан заново, и клип прыгает так же.
#[test]
fn a_reopened_project_hears_its_song_again() {
    let mut scene = scene();
    scene.follow_sound();
    let before = scene.growth(1.03);
    let saved = crate::project_file::encode(scene.window.app().document()).unwrap();
    let opened = crate::project_file::decode(&saved).unwrap();
    let origin = DocumentOrigin::File {
        identity: None,
        written_at: Some(std::time::SystemTime::UNIX_EPOCH),
    };
    scene.window.app().replace_document(opened, origin);
    scene.window.settle();
    scene.wait_until_heard();
    assert!((scene.growth(1.03) - before).abs() < 1e-6);
    let state = scene.window.app().controller.save_state();
    assert_eq!(
        state,
        crate::editor::SaveState::Saved,
        "прослушивание не правка"
    );
}

/// Пока мышь на плитке, файл уже слушают: движение видно до щелчка.
#[test]
fn the_song_is_heard_while_the_tile_is_only_tried() {
    let mut scene = scene();
    super::motion_tests::open_menu(&mut scene.window, MotionPlace::During);
    let tile = scene.window.harness.get_by_label("Animate: Follow sound");
    let place = tile.rect().center();
    scene.window.harness.hover_at(place);
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut largest = 0.0_f64;
    while largest < 0.05 {
        assert!(Instant::now() < deadline, "под мышью клип не двинулся");
        scene.window.harness.step();
        std::thread::sleep(Duration::from_millis(5));
        largest = largest.max(scene.growth(0.0));
    }
    assert!(motions(&mut scene.window, scene.clip).is_empty());
}

#[test]
fn moving_the_song_moves_the_beats() {
    let mut scene = scene();
    scene.follow_sound();
    let command = EditorCommand::MoveClip {
        clip: scene.song,
        to_track: scene.music,
        start: seconds(0.5),
    };
    scene.window.app().controller.apply(command).unwrap();
    scene.window.settle();
    assert!(scene.growth(1.03).abs() < 1e-3);
    assert!(scene.growth(1.53) > 0.1);
}

/// Ручки раздела: другой отрезок частот, другое движение, свои числа под «Details».
#[test]
fn knobs_change_what_is_heard_and_how_it_moves() {
    let mut scene = scene();
    scene.follow_sound();
    scene.window.harness.get_by_label("Treble").click();
    scene.window.settle();
    let ear = scene.kind().ear().cloned().unwrap();
    assert_eq!((ear.low, ear.high), (2_500.0, 20_000.0));
    assert!(scene.growth(1.03).abs() < 1e-2);

    scene.window.harness.get_by_label("Bass").click();
    scene.window.settle();
    let shown = |node: &egui_kittest::Node<'_>| node.value().as_deref() == Some("Pulse");
    let lists = scene.window.harness.get_all_by_role(Role::ComboBox);
    lists.into_iter().find(shown).unwrap().click();
    scene.window.settle();
    scene.window.harness.get_by_label("Swing").click();
    scene.window.settle();
    assert!(matches!(scene.kind(), MotionKind::Cycle(cycle) if cycle.kind == CycleKind::Swing));
    assert!(drawn(&mut scene.window, 1.03).rotation_degrees.abs() > 3.0);
}

/// Всё, что звучит, тише порога: вместо пустой полоски сказано, почему клип стоит.
#[test]
fn a_too_quiet_sound_says_why_nothing_moves() {
    let mut scene = scene();
    scene.follow_sound();
    let told = "Too quiet here. Try another range or Ignore below";
    assert!(scene.window.harness.query_by_label(told).is_none());
    // Песня едва слышна под клипом и гремит только в самом конце.
    for (at, percent) in [(0.0, 5.0), (7.0, 5.0), (7.1, 100.0)] {
        let command = EditorCommand::SetClipKeyframe {
            clip: scene.song,
            parameter: StyleParameter::Volume.into(),
            at: seconds(at),
            value: percent.into(),
        };
        scene.window.app().controller.apply(command).unwrap();
    }
    scene.window.settle();
    assert!(scene.window.harness.query_by_label(told).is_some());
}

/// Границы готовых отрезков берутся из файла настроек.
#[test]
fn ready_ranges_come_from_the_settings() {
    let mut scene = scene();
    let settings = PitchSettings {
        bass_ends_hz: 90.0,
        treble_starts_hz: f32::NAN,
    };
    scene
        .window
        .app()
        .change_settings(|own| own.pitch = settings);
    scene.window.settle();
    scene.follow_sound();
    assert_eq!(scene.kind().ear().unwrap().high, 90.0);
    assert_eq!(settings.borders().treble, 2_500.0);
}
