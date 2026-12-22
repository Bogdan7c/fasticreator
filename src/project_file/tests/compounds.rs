//! Составные клипы в файле: полный круг, версия и отказ от невозможных ссылок.
use crate::model::media::{MediaSourceSpec, MediaStreams};
use crate::model::project::restore::RestoreError;
use crate::model::project::{
    ClipOpError, ClipSpec, LinkPolicy, Material, Project, SequenceId, SourceEdit, TrackKind,
};
use crate::model::settings::ProjectSettings;
use crate::model::time::{Time, TimeRange};
use crate::project_file::LoadError;
use crate::project_file::read::decode;
use crate::project_file::write::encode;
use serde_json::{Value, json};

/// Составной клип внутри составного, с маркером и титром, плюс запасной в библиотеке.
fn nested_project() -> (Project, [SequenceId; 2]) {
    let links = LinkPolicy::PreserveLinks;
    let seconds = |value| Time::try_from_secs_f64(value).unwrap();
    let mut project = Project::new(ProjectSettings::default());
    project.add_track(TrackKind::Video, "V1");
    let streams = MediaStreams {
        video: true,
        audio: true,
    };
    let media = project
        .add_source(MediaSourceSpec::new("clip.mp4", streams, seconds(4.0)))
        .unwrap();
    let placed = project
        .place_material(
            Material::Media(media),
            SourceEdit::Append,
            Time::ZERO,
            links,
        )
        .unwrap();
    let inner = project
        .fold_into_compound(&[placed.main.clip], links)
        .unwrap();
    let range = TimeRange::new(seconds(1.0), seconds(2.0)).unwrap();
    let title = project
        .connect_clip(ClipSpec::text("Title", "Hello", range))
        .unwrap();
    let outer = project
        .fold_into_compound(&[inner.clips[0], title.main.clip], links)
        .unwrap();
    let ids = [inner.compound, outer.compound].map(SequenceId::Compound);
    project.enter_sequence(ids[1]).unwrap();
    project.add_marker(seconds(0.5)).unwrap();
    project.enter_sequence(SequenceId::Root).unwrap();
    (project, ids)
}

fn file_of(project: &Project) -> Value {
    serde_json::from_slice(&encode(project).unwrap()).unwrap()
}

fn reopen(file: &Value) -> Result<Project, LoadError> {
    decode(&serde_json::to_vec(file).unwrap())
}

#[test]
fn nested_compounds_survive_a_round_trip() {
    let (mut project, [inner, outer]) = nested_project();
    let restored = decode(&encode(&project).unwrap()).unwrap();
    assert_eq!(restored, project);
    assert_eq!(restored.open_sequence(), SequenceId::Root);
    assert_eq!(restored.montage(outer).unwrap().markers().len(), 1);
    // Сохранили, стоя внутри: в файле всё равно весь проект, и открывается он с главного.
    let from_root = encode(&project).unwrap();
    project.enter_sequence(inner).unwrap();
    assert_eq!(encode(&project).unwrap(), from_root);
}

/// Следующий новый клип не получает номер, занятый внутри составного.
#[test]
fn new_ids_after_loading_do_not_repeat_the_inner_ones() {
    let (project, _) = nested_project();
    let taken: Vec<_> = project.clips_everywhere().map(|clip| clip.id()).collect();
    let mut restored = decode(&encode(&project).unwrap()).unwrap();
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let added = restored
        .connect_clip(ClipSpec::text("New", "New", range))
        .unwrap();
    assert!(!taken.contains(&added.main.clip));
}

#[test]
fn a_project_without_compounds_keeps_the_old_version() {
    let (project, _) = nested_project();
    assert_eq!(file_of(&project)["version"], json!(5));
    let plain = file_of(&Project::new(ProjectSettings::default()));
    assert_eq!(plain["version"], json!(1));
    assert_eq!(plain["project"].get("compounds"), None);
}

#[test]
fn impossible_references_are_refused() {
    let (project, _) = nested_project();
    let file = file_of(&project);
    let text = serde_json::to_string(&file).unwrap();
    let ids: Vec<u64> = file["project"]["compounds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|compound| compound["id"].as_u64().unwrap())
        .collect();
    // Ссылка внутреннего на внешний замыкает круг, ссылка в никуда висит.
    let target = |id: u64| format!("\"compound\":{id}");
    assert!(text.contains(&target(ids[0])), "{text}");
    let circle = text.replace(&target(ids[0]), &target(ids[1]));
    let circle = reopen(&serde_json::from_str(&circle).unwrap());
    assert!(
        matches!(
            circle,
            Err(LoadError::Restore(RestoreError::ClipRejected(
                ClipOpError::CompoundIntoItself
            )))
        ),
        "{circle:?}"
    );
    let lost = text.replace(&target(ids[1]), &target(9_999));
    let lost = reopen(&serde_json::from_str(&lost).unwrap());
    assert!(lost.is_err(), "{lost:?}");
    let mut empty = file.clone();
    empty["project"]["compounds"][0]["length_ticks"] = json!(0);
    assert!(reopen(&empty).is_err());
}
