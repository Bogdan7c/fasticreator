//! Прежние проекты открываются целиком; повторное сохранение использует новый бренд.

use crate::model::fixtures::FixtureId;
use crate::project_file::schema::{
    FORMAT_NAME, FORMAT_VERSION, FORMER_FILE_EXTENSIONS, FORMER_FORMAT_NAMES,
};
use crate::project_file::write::encode;
use crate::project_file::{AtomicProjectWriter, LoadError, load_document, save_document};
use crate::test_support::{TempDir, fixture_project};
use std::fs;

#[test]
fn every_old_project_loads_and_resaves_as_fasticreator_without_losing_content() {
    let directory = TempDir::new("project-brand-migration");
    for fixture in FixtureId::ALL {
        let document = fixture_project(fixture);
        for (format, extension) in FORMER_FORMAT_NAMES.into_iter().zip(FORMER_FILE_EXTENSIONS) {
            let mut old_file: serde_json::Value =
                serde_json::from_slice(&encode(&document).unwrap()).unwrap();
            old_file["format"] = format.into();
            let old_bytes = serde_json::to_vec(&old_file).unwrap();
            let old_path = directory.file(&format!("{}.{extension}", fixture.token()));
            fs::write(&old_path, &old_bytes).unwrap();
            let loaded = load_document(&old_path).unwrap();
            assert_eq!(loaded.document, document);
            let new_path = directory.file(&format!("{}.fcreator", fixture.token()));
            save_document(&loaded.document, &new_path, &AtomicProjectWriter).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&new_path).unwrap()).unwrap();
            assert_eq!(saved["format"], FORMAT_NAME);
            assert_eq!(saved["version"], FORMAT_VERSION);
            assert_eq!(load_document(&new_path).unwrap().document, document);
            assert_eq!(fs::read(&old_path).unwrap(), old_bytes);
        }
    }
}

#[test]
fn old_brand_does_not_bypass_version_validation() {
    let directory = TempDir::new("old-project-newer-version");
    let path = directory.file("future.ocut");
    fs::write(
        &path,
        serde_json::to_vec(
            &serde_json::json!({"format": FORMER_FORMAT_NAMES[0], "version": FORMAT_VERSION + 1}),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(matches!(
        load_document(&path),
        Err(LoadError::UnsupportedVersion { .. })
    ));
}

#[test]
fn old_extension_does_not_make_an_unrelated_file_a_project() {
    let directory = TempDir::new("old-project-foreign-format");
    let path = directory.file("foreign.ocut");
    fs::write(&path, br#"{"format":"another-editor","version":1}"#).unwrap();
    assert!(matches!(
        load_document(&path),
        Err(LoadError::NotAProjectFile { .. })
    ));
}
