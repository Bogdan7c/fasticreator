//! Исправления распознанной речи в файле проекта.
use crate::{
    model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
        speech_fixes::SpeechFix,
        time::{Time, TimeRange},
    },
    project_file::{
        LoadError,
        read::decode,
        schema::{FORMAT_VERSION_WITHOUT_COLOR_PROFILES, FORMAT_VERSION_WITHOUT_LAYERS},
        write::encode,
    },
};
use serde_json::{Value, json};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

#[test]
fn a_correction_survives_the_file() {
    let mut project = Project::new(Default::default());
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new("talk", streams, seconds(20.0));
    let media = project.add_source(spec).unwrap();
    let plain = file_of(&project);
    assert_eq!(plain["version"], json!(FORMAT_VERSION_WITHOUT_LAYERS));
    assert!(plain["project"].get("speech_fixes").is_none());
    let fix = SpeechFix::new(seconds(1.0), seconds(2.0), "Анна Петрова").unwrap();
    let heard = TimeRange::new(seconds(0.0), seconds(1.0)).unwrap();
    project.fix_speech(media, fix, heard).unwrap();
    let mut file = file_of(&project);
    assert_eq!(
        file["version"],
        json!(FORMAT_VERSION_WITHOUT_COLOR_PROFILES)
    );
    let read = |file: &Value| decode(&serde_json::to_vec(file).unwrap());
    assert_eq!(read(&file).unwrap().speech_fixes(), project.speech_fixes());

    file["project"]["speech_fixes"][0]["text"] = json!(" ");
    assert!(matches!(read(&file), Err(LoadError::BrokenSpeechFix)));
    file["project"]["speech_fixes"][0]["text"] = json!("Анна");
    file["project"]["speech_fixes"][0]["source"] = json!(999);
    assert!(matches!(read(&file), Err(LoadError::Restore(_))));
}
