//! Громкость, баланс, соло и общий выход в файле проекта.
use crate::model::creative::EffectKind;
use crate::model::effects::{BuiltInEffect, EffectSettings};
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, Project, Speed, TrackEffectChange, TrackKind, TrackState};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::{Balance, TrackMix, Volume};
use crate::model::time::{Time, TimeRange};
use crate::project_file::read::decode;
use crate::project_file::schema::{
    FORMAT_VERSION_WITHOUT_CLEAN_VOICE, FORMAT_VERSION_WITHOUT_LAYERS,
    FORMAT_VERSION_WITHOUT_SOUND_CARE, FORMAT_VERSION_WITHOUT_SPOKEN_WORDS,
};
use crate::project_file::write::encode;
use serde_json::{Value, json};

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Project {
    decode(&serde_json::to_vec(file).unwrap()).unwrap()
}

#[test]
fn a_mix_survives_the_file() {
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Audio, "A1");
    for state in [
        TrackState::Volume(Volume::from_db(-7.35)),
        TrackState::Balance(Balance::from_percent(-40.0)),
        TrackState::Solo(true),
    ] {
        project.set_track_state(track, state).unwrap();
    }
    let settings = project.settings();
    let audio = settings.audio().with_master(Volume::from_db(2.5));
    project.set_settings(settings.with_audio(audio));
    let file = file_of(&project);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_SOUND_CARE);
    assert!(reopen(&file) == project);
}

/// Прежняя версия программы потеряла бы приглушение и ровный голос молча, поэтому такой файл
/// она открывать не должна.
#[test]
fn sound_care_survives_the_file_in_a_new_format() {
    for state in [
        TrackState::Role(RoleChoice::Chosen(SoundRole::Effects)),
        TrackState::Ducking(Ducking::from_db(9.0)),
    ] {
        let mut project = Project::new(Default::default());
        let track = project.add_track(TrackKind::Audio, "A1");
        project.set_track_state(track, state).unwrap();
        let file = file_of(&project);
        assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_CLEAN_VOICE);
        assert!(reopen(&file) == project, "{state:?}");
    }
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Audio, "A1");
    let settings = EffectSettings::new(BuiltInEffect::Compressor).with_value("ratio", 7);
    let change = TrackEffectChange::Add(EffectKind::BuiltIn(settings));
    project.change_track_effects(track, change).unwrap();
    let file = file_of(&project);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_CLEAN_VOICE);
    assert!(reopen(&file) == project);
    let mut project = Project::new(Default::default());
    let track = project.add_track(TrackKind::Audio, "A1");
    let length = Time::try_from_secs_f64(5.0).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let source = MediaSourceSpec::new("voice.wav", streams, length);
    let media = project.add_source(source).unwrap();
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let spec = ClipSpec::media_stream(
        "voice",
        media,
        MediaKind::Audio,
        range,
        Time::ZERO,
        Speed::NORMAL,
    );
    let clip = project.add_clip(track, spec).unwrap();
    let care = VoiceCare::default().with_evenness(70.0);
    project.set_clip_voice_care(clip, care).unwrap();
    let file = file_of(&project);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_CLEAN_VOICE);
    assert!(reopen(&file) == project);
    project
        .set_clip_voice_care(clip, care.with_cleaning(85.0))
        .unwrap();
    let file = file_of(&project);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_SPOKEN_WORDS);
    assert!(reopen(&file) == project);
}

/// Пока громкость не трогали, файл открывают и прежние версии программы.
#[test]
fn an_untouched_mix_keeps_the_old_format() {
    let mut project = Project::new(Default::default());
    project.add_track(TrackKind::Audio, "A1");
    let file = file_of(&project);
    assert_eq!(file["version"], FORMAT_VERSION_WITHOUT_LAYERS);
    let track = &file["project"]["tracks"][0];
    for field in ["solo", "volume_db", "balance"] {
        assert!(track.get(field).is_none(), "{field}");
    }
    assert!(reopen(&file) == project);
}

#[test]
fn volumes_beyond_the_scale_are_pressed_to_its_edge() {
    let mut project = Project::new(Default::default());
    project.add_track(TrackKind::Audio, "A1");
    let mut file = file_of(&project);
    file["project"]["tracks"][0]["volume_db"] = json!(500.0);
    file["project"]["tracks"][0]["balance"] = json!(-1e9);
    let mix = reopen(&file).tracks()[0].mix();
    let expected = TrackMix {
        volume: Volume::LOUDEST,
        balance: Balance::from_percent(-100.0),
        ..TrackMix::default()
    };
    assert_eq!(mix, expected);
}

/// Соло на видеодорожке заглушило бы весь звук, а снять его в окне негде.
#[test]
fn a_picture_track_gets_no_mix_from_the_file() {
    let mut project = Project::new(Default::default());
    project.add_track(TrackKind::Video, "V1");
    let mut file = file_of(&project);
    let track = &mut file["project"]["tracks"][0];
    track["solo"] = json!(true);
    track["volume_db"] = json!(-20.0);
    assert_eq!(reopen(&file).tracks()[0].mix(), TrackMix::default());
}
