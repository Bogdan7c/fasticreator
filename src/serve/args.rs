//! Ключи запуска службы.
use crate::session::door::{Access, Allowed, Level, SettingsAccess};
use protocol::{Decision, Grant, Right};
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
    pub extras: Extras,
}

/// Что разрешили сверх ступени. Без окна спросить владельца не у кого, поэтому говорит он это заранее, ключом запуска.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Extras {
    /// Выводить видео, не спрашивая.
    pub exports: bool,
    /// Читать записи чёрного ящика.
    pub reads_records: bool,
    /// Заказывать захват и менять, как и сколько программа считает.
    pub engineers: bool,
    /// Скачивать модели нейросетей.
    pub models: Allowed,
    /// Читать или менять настройки программы.
    pub settings: SettingsAccess,
    /// Класть на личные полки человека и убирать с них.
    pub shelves: Allowed,
    /// Приносить код своих эффектов.
    pub own_effects: Allowed,
}

impl Extras {
    /// Узнаёт ключ. `false` — этот ключ не о правах.
    pub fn take(&mut self, flag: &str) -> bool {
        match flag {
            "--export" => self.exports = true,
            "--diagnostics" => self.reads_records = true,
            "--engineering" => self.engineers = true,
            "--network" => self.models = Allowed::Yes,
            // Кто назвал оба ключа, просит большего из них.
            "--read-settings" if self.settings.changes() => {}
            "--read-settings" => self.settings = SettingsAccess::See,
            "--change-settings" => self.settings = SettingsAccess::Change,
            "--change-shelves" => self.shelves = Allowed::Yes,
            "--own-effects" => self.own_effects = Allowed::Yes,
            _ => return false,
        }
        true
    }

    /// Выдачи ядру: ступень, папки и разрешённое сверх них.
    pub fn grants(self, level: Level, folders: Vec<String>) -> Vec<Grant> {
        let usual = Access::usual(level);
        let access = Access {
            folders,
            export: if self.exports {
                Decision::Allow
            } else {
                usual.export
            },
            settings: self.settings,
            shelves: self.shelves,
            own_effects: self.own_effects,
            models: self.models,
            ..usual
        };
        let records = self.reads_records.then_some(Right::ReadDeep);
        let engineering = self.engineers.then_some(Right::Engineering);
        access.grants_with(records.into_iter().chain(engineering))
    }
}

pub(super) fn read(args: &[String]) -> Result<Asked, String> {
    let (mut project, mut workspace) = (None, None);
    let (mut level, mut folders) = (None, Vec::new());
    let mut extras = Extras::default();
    let mut is_streamed = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(Asked::Help),
            "--stdin" => is_streamed = true,
            "--level" => level = Some(level_named(value(&mut args, arg)?)?),
            "--folder" => folders.push(value(&mut args, arg)?.to_owned()),
            "--workspace" => workspace = Some(PathBuf::from(value(&mut args, arg)?)),
            flag if extras.take(flag) => {}
            flag if flag.starts_with('-') => return Err(format!("Unknown option {flag}.")),
            path if project.is_none() => project = Some(PathBuf::from(path)),
            _ => return Err("Only one project can be served.".to_owned()),
        }
    }
    let has_rights = level.is_some() || !folders.is_empty() || extras != Extras::default();
    if !is_streamed && has_rights {
        return Err(
            "--level, --folder, --export, --diagnostics, --engineering, --network, --read-settings, \
             --change-settings, --change-shelves and --own-effects describe the program at the other end of --stdin; everyone \
             else is a connector with rights of its own."
                .to_owned(),
        );
    }
    let launcher = is_streamed.then(|| Launcher {
        level: level.unwrap_or(Level::Edit),
        folders,
        extras,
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
