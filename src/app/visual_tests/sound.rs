//! Микшер с живыми уровнями и линия громкости с точками.

use super::{Evidence, evidence, harness_with, settle};
use crate::app::EditorApp;
use crate::editor::{
    EditorCommand,
    volume_edit::{commands_for_line, with_point_at},
};
use crate::model::creative::EffectKind;
use crate::model::effects::BuiltInEffect;
use crate::model::fixtures::FixtureId;
use crate::model::project::{TrackEffectChange, TrackKind, TrackState, VolumeLine};
use crate::model::sound_care::{Ducking, VoiceCare};
use crate::model::sound_mix::{Balance, Volume};
use crate::model::time::Time;
use crate::session::services::media::fake::VoiceAnswer;
use egui::Vec2;
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::audio::{Loudness, SoundLevels, TrackLevel};
use std::time::{Duration, Instant};

pub(super) fn gallery(mode: Evidence) {
    let mut ui = mixed_window("version = 2\ntheme = \"dark\"\n");
    evidence(&mut ui, "mixer", mode);
    open_role_menu(&mut ui);
    evidence(&mut ui, "track-role-menu", mode);
    let mut ui = mixed_window("version = 2\ntheme = \"light\"\n");
    evidence(&mut ui, "light-mixer", mode);
    let mut ui = cleaned_window();
    evidence(&mut ui, "clean-voice", mode);
}

/// Голос клипа чистится: инспектор показывает силу и сколько уже готово.
fn cleaned_window() -> Harness<'static, EditorApp> {
    let settings = "version = 2\ntheme = \"dark\"\n";
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 780.0), settings);
    let app = ui.state_mut();
    let mut tracks = app.document().tracks().iter();
    let voice = tracks.find(|track| track.kind() == TrackKind::Audio && !track.clips().is_empty());
    let voice = &voice.unwrap().clips()[0];
    let (clip, media) = (voice.id(), voice.media_source().unwrap());
    // У материала этого монтажа файла нет, а без файла нечего и чистить.
    let path = "/media/evening.mp3".to_owned();
    let care = VoiceCare::default()
        .with_cleaning(80.0)
        .with_evenness(100.0);
    // Звука здесь четыре минуты: первая готова, вторую чистят.
    app.fake_voices.answer(VoiceAnswer::StuckAt {
        minute: 1,
        share: 0.68,
    });
    for command in [
        EditorCommand::RelinkMediaSource { media, path },
        EditorCommand::SetClipVoiceCare { clip, care },
    ] {
        app.controller.apply(command).unwrap();
    }
    app.state.select_clip(clip);
    settle(&mut ui);
    let until = Instant::now() + Duration::from_secs(20);
    while ui.query_by_label("Cleaning the voice: 42%").is_none() {
        let told = &ui.state().state.voice_cleaning;
        assert!(Instant::now() < until, "доля так и не показана: {told:?}");
        settle(&mut ui);
    }
    ui
}

/// То же окно без эталона: сверяет точки только та карта, на которой он снят, а показана ли доля, видно на любой.
#[test]
fn the_share_of_a_cleaned_voice_is_shown() {
    drop(cleaned_window());
}

/// Музыке велено уступать речи, и меню её дорожки открыто.
fn open_role_menu(ui: &mut Harness<'static, EditorApp>) {
    let app = ui.state_mut();
    let mut tracks = app.document().tracks().iter();
    let track = tracks.find(|track| track.mix().solo).unwrap().id();
    let state = TrackState::Ducking(Ducking::USUAL);
    let command = EditorCommand::SetTrackState { track, state };
    app.controller.apply(command).unwrap();
    let low_cut = EffectKind::from(BuiltInEffect::HighPass);
    let change = TrackEffectChange::Add(low_cut);
    let command = EditorCommand::ChangeTrackEffects { track, change };
    app.controller.apply(command).unwrap();
    let mut marks = ui.get_all_by_label("Audio 1 role");
    marks.next().unwrap().click();
    drop(marks);
    settle(ui);
}

/// Музыка тише речи, на ней две точки громкости, общий выход упёрся в ограничитель.
fn mixed_window(settings: &str) -> Harness<'static, EditorApp> {
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 780.0), settings);
    let app = ui.state_mut();
    let sounds = app.document().tracks().iter();
    let track = sounds
        .filter(|track| track.kind() == TrackKind::Audio)
        .find(|track| !track.clips().is_empty())
        .unwrap();
    let (id, clip) = (track.id(), &track.clips()[0]);
    let part = |share: f64| Time::from_ticks((clip.duration().ticks() as f64 * share) as i64);
    let mut line = VolumeLine::Level(Volume::from_db(-14.0));
    for share in [0.3, 0.45] {
        line = with_point_at(&line, part(share)).unwrap();
    }
    let VolumeLine::Keys(mut keys) = line else {
        unreachable!("точки уже поставлены")
    };
    keys.upsert(part(0.45), Volume::from_db(2.0).percent())
        .unwrap();
    let commands = [
        EditorCommand::Group(commands_for_line(
            clip.id(),
            &clip.volume_line(),
            &VolumeLine::Keys(keys),
        )),
        EditorCommand::SetTrackState {
            track: id,
            state: TrackState::Volume(Volume::from_db(-6.0)),
        },
        EditorCommand::SetTrackState {
            track: id,
            state: TrackState::Balance(Balance::from_percent(-30.0)),
        },
        EditorCommand::SetTrackState {
            track: id,
            state: TrackState::Solo(true),
        },
    ];
    for command in commands {
        app.controller.apply(command).unwrap();
    }
    app.fake_playback().state().levels = SoundLevels {
        output: [0.89, 0.71],
        reduction_db: 2.4,
        loudness: Loudness {
            short_term: Some(-12.8),
            integrated: Some(-14.2),
        },
        tracks: vec![TrackLevel {
            track: id.value(),
            peaks: [0.5, 0.22],
        }],
    };
    ui.get_by_label("Mixer").click();
    settle(&mut ui);
    ui
}
