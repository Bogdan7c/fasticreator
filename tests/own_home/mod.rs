//! Программа, запущенная тестом, живёт в своих папках: настройки, модели и кеш человека она не видит и не трогает.
use std::{path::Path, process::Command};

/// Команда запуска редактора с личными папками внутри папки сборки.
pub fn editor() -> Command {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("own-home");
    let program = env!("CARGO_BIN_EXE_fasticreator").into();
    let tree = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut command = Command::new(engine::test_program::editor(program, tree));
    command.env("HOME", &home);
    for (variable, folder) in [
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "data"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
    ] {
        command.env(variable, home.join(folder));
    }
    command
}
