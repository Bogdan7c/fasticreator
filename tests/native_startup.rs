//! Проверяем настоящий binary: CLI не открывает окно, startup failure сохраняет cause.
#![cfg(target_os = "linux")]

mod own_home;

use std::process::Command;

fn without_desktop() -> Command {
    let mut command = own_home::editor();
    command
        .env("FASTICREATOR_HOST", "native")
        .env("WAYLAND_DISPLAY", "fasticreator-s19-nonexistent-display")
        .env("DISPLAY", "invalid-fasticreator-display");
    command
}

#[test]
fn list_fixtures_works_without_window_or_gpu() {
    let output = without_desktop().arg("--list-fixtures").output().unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("demo") && text.contains("empty") && text.contains("--workspace"));
}

#[test]
fn unavailable_display_returns_startup_cause_instead_of_success() {
    let output = without_desktop()
        .args(["--fixture", "empty"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("Не удалось создать Linux event loop"),
        "{error}"
    );
    assert!(
        error.contains("Caused by:"),
        "Underlying backend cause was lost: {error}"
    );
}

#[test]
fn invalid_host_is_rejected_before_native_startup() {
    let output = without_desktop()
        .env("FASTICREATOR_HOST", "unknown-host")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("unknown-host"), "{error}");
    assert!(!error.contains("Linux event loop"), "{error}");
}

#[test]
fn removed_legacy_host_returns_a_clear_error_before_native_startup() {
    let output = without_desktop()
        .env("FASTICREATOR_HOST", "legacy")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("legacy host removed"), "{error}");
    assert!(!error.contains("Linux event loop"), "{error}");
}

/// Программа под новым именем находит настройки, оставшиеся от прежнего.
#[test]
fn the_first_start_takes_over_the_folders_of_the_former_name() {
    let shared = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("former-name");
    if shared.exists() {
        std::fs::remove_dir_all(&shared).unwrap();
    }
    std::fs::create_dir_all(shared.join("fasticut")).unwrap();
    std::fs::write(shared.join("fasticut/workspace.toml"), "version = 1\n").unwrap();
    let status = without_desktop()
        .env("XDG_CONFIG_HOME", &shared)
        .arg("--list-fixtures")
        .status()
        .unwrap();
    assert!(status.success());
    for name in ["fasticreator", "fasticut"] {
        let kept = std::fs::read_to_string(shared.join(name).join("workspace.toml"));
        assert_eq!(kept.unwrap(), "version = 1\n", "{name}");
    }
}
