//! Переименование рабочего пространства: чтение старого файла, запись нового и честные отказы.

use super::store::{FILE_NAME, encode};
use super::{LoadOutcome, UiScale, WorkspaceError, WorkspaceSettings, WorkspaceStore};
use crate::config::LayoutConfig;
use crate::test_support::TempDir;
use std::fs;

fn old_path(directory: &TempDir) -> std::path::PathBuf {
    directory.file(&format!("opencut/{FILE_NAME}"))
}

fn write_old_settings(directory: &TempDir, settings: &WorkspaceSettings) {
    let path = old_path(directory);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, encode(settings).unwrap()).unwrap();
}

#[test]
fn old_settings_load_and_save_under_the_new_brand_without_changing_the_original() {
    let directory = TempDir::new("workspace-brand-migration");
    let settings = WorkspaceSettings {
        scale: UiScale::Percent125,
        library_visible: false,
        pause_on_scrub: false,
        ..WorkspaceSettings::default()
    };
    write_old_settings(&directory, &settings);
    let old_contents = fs::read(old_path(&directory)).unwrap();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    assert_eq!(
        store.load(&LayoutConfig::default()),
        LoadOutcome::Loaded(settings.clone())
    );
    store.save(&settings).unwrap();
    let current_path = directory.file(&format!("fasticreator/{FILE_NAME}"));
    assert_eq!(
        WorkspaceStore::at(current_path).load(&LayoutConfig::default()),
        LoadOutcome::Loaded(settings)
    );
    assert_eq!(fs::read(old_path(&directory)).unwrap(), old_contents);
}

#[test]
fn current_settings_take_priority_over_old_settings() {
    let directory = TempDir::new("workspace-brand-priority");
    write_old_settings(&directory, &WorkspaceSettings::default());
    let current = WorkspaceSettings {
        scale: UiScale::Percent150,
        ..WorkspaceSettings::default()
    };
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    store.save(&current).unwrap();
    assert_eq!(
        store.load(&LayoutConfig::default()),
        LoadOutcome::Loaded(current)
    );
}

#[test]
fn broken_current_settings_do_not_silently_fall_back_to_old_settings() {
    let directory = TempDir::new("workspace-brand-broken-current");
    write_old_settings(&directory, &WorkspaceSettings::default());
    let current_path = directory.file(&format!("fasticreator/{FILE_NAME}"));
    fs::create_dir_all(current_path.parent().unwrap()).unwrap();
    fs::write(current_path, "version = [").unwrap();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    assert!(matches!(
        store.load(&LayoutConfig::default()),
        LoadOutcome::Rejected {
            error: WorkspaceError::Malformed { .. },
            ..
        }
    ));
}

#[test]
fn old_read_failure_reports_the_old_path() {
    let directory = TempDir::new("workspace-brand-read-failure");
    let path = old_path(&directory);
    fs::create_dir_all(&path).unwrap();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    assert!(
        matches!(store.load(&LayoutConfig::default()), LoadOutcome::Rejected { error: WorkspaceError::Read { path: found, .. }, .. } if found == path)
    );
}

#[test]
fn absent_current_and_old_files_use_defaults_without_creating_directories() {
    let directory = TempDir::new("workspace-brand-missing");
    let layout = LayoutConfig::default();
    let store = WorkspaceStore::in_config_directory(directory.path().to_owned());
    assert_eq!(
        store.load(&layout),
        LoadOutcome::Missing(WorkspaceSettings::from_layout(&layout))
    );
    assert!(directory.entries().is_empty());
}

#[test]
fn explicit_workspace_path_never_reads_a_neighbouring_old_file() {
    let directory = TempDir::new("workspace-brand-explicit");
    write_old_settings(
        &directory,
        &WorkspaceSettings {
            scale: UiScale::Percent150,
            ..WorkspaceSettings::default()
        },
    );
    let layout = LayoutConfig::default();
    let store = WorkspaceStore::at(directory.file(&format!("fasticreator/{FILE_NAME}")));
    assert_eq!(
        store.load(&layout),
        LoadOutcome::Missing(WorkspaceSettings::from_layout(&layout))
    );
}
