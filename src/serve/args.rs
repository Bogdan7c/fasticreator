//! Ключи запуска службы.
use crate::session::door::Level;
use std::{path::PathBuf, slice::Iter};

pub(super) enum Asked {
    Help,
    Run(Line),
}

pub(super) struct Line {
    pub project: Option<PathBuf>,
    /// Что можно программе, которая нас запустила. `None` — с ней не говорят.
    pub launcher: Option<Launcher>,
    pub workspace: Option<PathBuf>,
}

pub(super) struct Launcher {
    pub level: Level,
    pub folders: Vec<String>,
}

pub(super) fn read(args: &[String]) -> Result<Asked, String> {
    let (mut project, mut workspace) = (None, None);
    let (mut level, mut folders) = (None, Vec::new());
    let mut is_streamed = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Asked::Help),
            "--stdin" => is_streamed = true,
            "--level" => level = Some(level_named(value(&mut args, arg)?)?),
            "--folder" => folders.push(value(&mut args, arg)?.to_owned()),
            "--workspace" => workspace = Some(PathBuf::from(value(&mut args, arg)?)),
            flag if flag.starts_with('-') => return Err(format!("Unknown option {flag}.")),
            path if project.is_none() => project = Some(PathBuf::from(path)),
            _ => return Err("Only one project can be served.".to_owned()),
        }
    }
    if !is_streamed && (level.is_some() || !folders.is_empty()) {
        return Err(
            "--level and --folder describe the program at the other end of --stdin; \
             everyone else is a connector with rights of its own."
                .to_owned(),
        );
    }
    let launcher = is_streamed.then(|| Launcher {
        level: level.unwrap_or(Level::Edit),
        folders,
    });
    Ok(Asked::Run(Line {
        project,
        launcher,
        workspace,
    }))
}

/// Значение ключа, которое идёт следом за ним.
pub(super) fn value<'a>(args: &mut Iter<'a, String>, flag: &str) -> Result<&'a str, String> {
    let value = args.next().map(String::as_str);
    value.ok_or_else(|| format!("{flag} needs a value."))
}

/// Ступень прав, как её пишут в командной строке: `watch`, `suggest`, `edit`.
pub(super) fn level_named(name: &str) -> Result<Level, String> {
    let known = Level::ALL
        .into_iter()
        .find(|level| level_word(*level) == name);
    known.ok_or_else(|| {
        let words = Level::ALL.map(level_word).join(", ");
        format!("There is no level “{name}”. Choose one of: {words}.")
    })
}

pub(super) const fn level_word(level: Level) -> &'static str {
    match level {
        Level::NoAccess => "none",
        Level::Watch => "watch",
        Level::Suggest => "suggest",
        Level::Edit => "edit",
    }
}
