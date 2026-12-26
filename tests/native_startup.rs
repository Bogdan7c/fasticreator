//! Проверяем настоящий binary: CLI не открывает окно, startup failure сохраняет cause.
#![cfg(target_os = "linux")]

use std::process::Command;

fn without_desktop() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fasticreator"));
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
