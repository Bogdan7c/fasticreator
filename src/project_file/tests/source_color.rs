//! Профили цвета в файле проекта.
use crate::model::{
    media::{MediaKind, MediaSourceSpec, MediaStreams},
    project::Project,
    source_color::SourceColor,
    time::Time,
};
use crate::project_file::{
    LoadError,
    read::decode,
    schema::{FORMAT_VERSION_WITHOUT_LAYERS, FORMAT_VERSION_WITHOUT_LUTS},
    write::encode,
};
use color::Profile;
use serde_json::{Value, json};

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

#[test]
fn every_profile_survives_the_file() {
    let mut project = Project::new(Default::default());
    let length = Time::try_from_secs_f64(20.0).unwrap();
    let spec = MediaSourceSpec::new("clip", MediaStreams::only(MediaKind::Video), length);
    let media = project.add_source(spec).unwrap();
    let plain = file_of(&project);
    assert_eq!(plain["version"], json!(FORMAT_VERSION_WITHOUT_LAYERS));
    assert!(
        plain["project"]["sources"][0]
            .get("color_profile")
            .is_none()
    );
    let read = |file: &Value| decode(&serde_json::to_vec(file).unwrap());
    for profile in Profile::ALL {
        let color = SourceColor::Profile(profile);
        project.set_source_color(&[media], color).unwrap();
        let file = file_of(&project);
        assert_eq!(file["version"], json!(FORMAT_VERSION_WITHOUT_LUTS));
        let restored = read(&file).unwrap();
        assert_eq!(restored.media_source(media).unwrap().color(), color);
    }
    let mut file = file_of(&project);
    file["project"]["sources"][0]["color_profile"] = json!("future_log");
    let key = "future_log".to_owned();
    assert_eq!(
        read(&file).unwrap_err(),
        LoadError::UnknownColorProfile { key }
    );
}
