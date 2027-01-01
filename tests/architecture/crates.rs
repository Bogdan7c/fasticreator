//! Зависимости крейтов по `cargo metadata` (контракты, раздел 1) и то, на каких системах крейт проверяется.
//!
//! Одна таблица на все нужды: правила зависимостей, профиль `portable` и проверка под мобильные цели.
//! Крейт, которого в таблице нет, роняет проверку: новый крейт не может молча остаться без правил.

use super::{Lockfile, Problem, ratchet::Finding};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
};

/// Внешние крейты, привязывающие к окну, видеокарте, FFmpeg и звуковому устройству. `*` — любое продолжение.
const WINDOW: &[&str] = &[
    "egui",
    "egui-*",
    "egui_*",
    "eframe",
    "winit",
    "wayland-*",
    "ashpd",
    "rfd",
];
const CARD: &[&str] = &["ash", "ash-window", "wgpu"];
const FFMPEG: &[&str] = &["ffmpeg-*", "rusty_ffmpeg"];
const SOUND: &[&str] = &["cpal"];
/// У службы нет окна, но диалоги и портал ей не запрещены контрактом.
const NO_INTERFACE: &[&str] = &["egui", "egui-*", "winit"];

const HEADLESS: &[&[&str]] = &[WINDOW, CARD, FFMPEG, SOUND];

/// Библиотеки без системных привязок: ядру можно опираться только на них и на крейты ядра.
const PURE: &[&str] = &[
    "color",
    "effect-catalog",
    "essence",
    "figures",
    "formula",
    "free-place",
    "lettering",
    "measure",
    "model-store",
    "projection",
    "property",
    "scripting",
    "sheets",
    "svg-picture",
    "template-file",
];

/// Каким крейтам своего репозитория разрешено быть прямой зависимостью.
#[derive(Clone, Copy)]
enum Internal {
    /// Чистые библиотеки и названные крейты ядра.
    PureAnd(&'static [&'static str]),
    Only(&'static [&'static str]),
    AllBut(&'static [&'static str]),
}

/// Где крейт собирается и проверяется.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Linux, Windows, macOS, Android и iOS.
    Mobile,
    /// Linux, Windows и macOS.
    Desktop,
    /// Вне Linux собирается только библиотека: тесты и примеры берут видеокарту.
    DesktopLibraryOutsideLinux,
    /// Linux и macOS; код ещё не собирается на Windows.
    Unix,
    Linux,
}

struct Rule {
    name: &'static str,
    banned: &'static [&'static [&'static str]],
    internal: Internal,
    reach: Reach,
}

const fn pure(name: &'static str, reach: Reach) -> Rule {
    Rule {
        name,
        banned: HEADLESS,
        internal: Internal::PureAnd(&["trace"]),
        reach,
    }
}

const fn core(name: &'static str, internal: Internal) -> Rule {
    Rule {
        name,
        banned: HEADLESS,
        internal,
        reach: Reach::Mobile,
    }
}

const fn platform(name: &'static str, banned: &'static [&'static [&'static str]]) -> Rule {
    Rule {
        name,
        banned,
        internal: Internal::AllBut(&["fasticreator", "fasticreator-ui"]),
        reach: Reach::Linux,
    }
}

const RULES: &[Rule] = &[
    pure("color", Reach::Mobile),
    pure("effect-catalog", Reach::Mobile),
    pure("essence", Reach::Mobile),
    pure("figures", Reach::Mobile),
    pure("formula", Reach::DesktopLibraryOutsideLinux),
    pure("free-place", Reach::Mobile),
    // Шрифты системы: на мобильных целях не проверялся.
    pure("lettering", Reach::Desktop),
    // `rustix::fs` и C-сборка TLS.
    pure("model-store", Reach::Unix),
    // Тянет `lettering` и `formula`: дальше них не собирается.
    pure("measure", Reach::DesktopLibraryOutsideLinux),
    pure("projection", Reach::Mobile),
    pure("property", Reach::Mobile),
    // QuickJS не несёт готовых привязок для Android и iOS.
    pure("scripting", Reach::Desktop),
    pure("sheets", Reach::Mobile),
    pure("svg-picture", Reach::Mobile),
    pure("template-file", Reach::Mobile),
    // Крейты из контрактов: правила действуют с первого дня их появления.
    core("trace", Internal::Only(&[])),
    // Описания инструментов и счёт долей такта документ берёт у `sound`; обратно ссылаться нельзя.
    core("document", Internal::PureAnd(&["trace", "sound"])),
    // `free-place` ставит готовый пакет на место, не затирая чужого.
    core("recorder", Internal::Only(&["trace", "free-place"])),
    core("sound", Internal::PureAnd(&["trace"])),
    core("protocol", Internal::Only(&["trace"])),
    core(
        "operations",
        Internal::PureAnd(&["trace", "document", "protocol", "sound"]),
    ),
    core(
        "kernel",
        Internal::PureAnd(&["trace", "document", "protocol", "operations"]),
    ),
    // `pipes` ей нужен только в Windows.
    core("client", Internal::Only(&["protocol", "pipes"])),
    // Каналы для чужих программ. На телефоне ядро встраивают, а не открывают дверью: там он не проверялся.
    Rule {
        name: "channel",
        banned: HEADLESS,
        internal: Internal::Only(&["trace", "protocol", "kernel", "pipes"]),
        reach: Reach::Desktop,
    },
    // Именованные каналы Windows; на остальных системах крейт пуст.
    Rule {
        name: "pipes",
        banned: HEADLESS,
        internal: Internal::Only(&[]),
        reach: Reach::Desktop,
    },
    platform("engine", &[WINDOW]),
    platform("service", &[NO_INTERFACE]),
    platform("gpu", &[WINDOW]),
    platform("media-engine", &[WINDOW]),
    platform("neural", &[WINDOW]),
    platform("physics", &[WINDOW]),
    Rule {
        name: "fasticreator-ui",
        banned: &[CARD, FFMPEG, SOUND],
        internal: Internal::Only(&[]),
        reach: Reach::Desktop,
    },
    Rule {
        name: "fasticreator",
        banned: &[],
        internal: Internal::AllBut(&[]),
        reach: Reach::Linux,
    },
    // Запускает проверки там, где приложение не собирается.
    Rule {
        name: "xtask",
        banned: HEADLESS,
        internal: Internal::Only(&[]),
        reach: Reach::Desktop,
    },
];

/// Крейты, чьё появление ожидается по контрактам.
const PLANNED: &[&str] = &[
    "trace",
    "document",
    "protocol",
    "operations",
    "kernel",
    "recorder",
    "sound",
    "client",
    "channel",
    "engine",
    "service",
];

/// Чьи зависимости видны проверке.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graph {
    EveryPlatform,
    HostOnly,
}

pub struct Member {
    pub name: String,
    /// `имя@версия` для `cargo -p`: одно имя бывает и у крейта из реестра.
    pub spec: String,
    pub folder: PathBuf,
}

pub struct Workspace {
    pub root: PathBuf,
    pub members: Vec<Member>,
    pub graph: Graph,
    /// Имя каждого пакета графа по его идентификатору.
    names: BTreeMap<String, String>,
    member_ids: BTreeMap<String, String>,
    /// Обычные и сборочные зависимости: тестовые в программу не входят.
    edges: BTreeMap<String, Vec<String>>,
}

impl Workspace {
    pub fn read(root: &Path, lockfile: Lockfile) -> Result<Self> {
        let (metadata, graph) = dependency_graph(root, lockfile)?;
        Self::parse(root, &metadata, graph).context("неожиданный ответ cargo metadata")
    }

    fn parse(root: &Path, metadata: &Value, graph: Graph) -> Option<Self> {
        let mut names = BTreeMap::new();
        let mut folders = BTreeMap::new();
        let mut versions = BTreeMap::new();
        for package in metadata["packages"].as_array()? {
            let id = package["id"].as_str()?;
            names.insert(id.to_owned(), package["name"].as_str()?.to_owned());
            versions.insert(id.to_owned(), package["version"].as_str()?.to_owned());
            let manifest = Path::new(package["manifest_path"].as_str()?);
            folders.insert(id.to_owned(), manifest.parent()?.to_path_buf());
        }
        let mut members = Vec::new();
        let mut member_ids = BTreeMap::new();
        for id in metadata["workspace_members"].as_array()? {
            let id = id.as_str()?;
            let name = names.get(id)?.clone();
            member_ids.insert(id.to_owned(), name.clone());
            members.push(Member {
                spec: format!("{name}@{}", versions.get(id)?),
                name,
                folder: folders.get(id)?.clone(),
            });
        }
        let mut edges = BTreeMap::new();
        for node in metadata["resolve"]["nodes"].as_array()? {
            let mut used = Vec::new();
            for dependency in node["deps"].as_array()? {
                let ships = dependency["dep_kinds"]
                    .as_array()?
                    .iter()
                    .any(|kind| kind["kind"].as_str() != Some("dev"));
                if ships {
                    used.push(dependency["pkg"].as_str()?.to_owned());
                }
            }
            edges.insert(node["id"].as_str()?.to_owned(), used);
        }
        members.sort_by(|left, right| left.name.cmp(&right.name));
        Some(Self {
            root: root.to_path_buf(),
            members,
            names,
            member_ids,
            edges,
            graph,
        })
    }

    pub fn waiting(&self) -> Vec<&'static str> {
        PLANNED
            .iter()
            .copied()
            .filter(|planned| !self.members.iter().any(|member| member.name == *planned))
            .collect()
    }

    /// Крейты, которые проверяются на этой системе: спецификация для `cargo -p` и охват.
    pub fn built_on(&self, wanted: impl Fn(Reach) -> bool) -> Vec<(&str, Reach)> {
        self.members
            .iter()
            .filter_map(|member| {
                let rule = rule(&member.name)?;
                wanted(rule.reach).then_some((member.spec.as_str(), rule.reach))
            })
            .collect()
    }

    pub fn check(&self, findings: &mut Vec<Finding>, problems: &mut Vec<Problem>) {
        for (id, name) in &self.member_ids {
            let Some(rule) = rule(name) else {
                problems.push(Problem {
                    rule: "crate",
                    message: format!(
                        "у крейта `{name}` нет правил зависимостей: впишите его в `RULES` файла \
                         tests/architecture/crates.rs"
                    ),
                });
                continue;
            };
            let mut banned = BTreeSet::new();
            for direct in self.edges.get(id).into_iter().flatten() {
                if let Some(other) = self.member_ids.get(direct)
                    && other != name
                    && !rule.internal.allows(other)
                {
                    banned.insert(other.clone());
                }
            }
            banned.extend(self.reached(id, rule.banned));
            findings.extend(banned.into_iter().map(|target| Finding {
                rule: "crate",
                file: name.clone(),
                target,
                line: 0,
            }));
        }
    }

    /// Запрещённые пакеты среди всех зависимостей крейта, прямых и чужих.
    fn reached(&self, from: &str, banned: &[&[&str]]) -> BTreeSet<String> {
        let mut seen = BTreeSet::from([from]);
        let mut queue = vec![from];
        let mut found = BTreeSet::new();
        while let Some(id) = queue.pop() {
            for next in self.edges.get(id).into_iter().flatten() {
                if !seen.insert(next) {
                    continue;
                }
                match self.names.get(next) {
                    Some(name) if matches_any(banned, name) => {
                        found.insert(name.clone());
                    }
                    _ => queue.push(next),
                }
            }
        }
        found
    }
}

impl Internal {
    fn allows(self, name: &str) -> bool {
        match self {
            Self::PureAnd(named) => PURE.contains(&name) || named.contains(&name),
            Self::Only(named) => named.contains(&name),
            Self::AllBut(named) => !named.contains(&name),
        }
    }
}

/// Откуда `cargo metadata` берёт крейты.
#[derive(Clone, Copy)]
enum Source {
    /// Только уже скачанное.
    Cached,
    /// Можно скачать недостающее.
    Network,
}

/// Граф всех систем, а когда он недоступен без сети (крейты чужих платформ не скачаны) — граф этой.
///
/// Сначала без сети: проверка внутри `cargo --offline test` не должна ходить за крейтами сама.
fn dependency_graph(root: &Path, lockfile: Lockfile) -> Result<(Value, Graph)> {
    let cached = metadata(root, lockfile, Source::Cached, &[]);
    let whole = match (cached, lockfile) {
        (Err(_), Lockfile::MustMatch) => metadata(root, lockfile, Source::Network, &[]),
        // Копию с поломкой проверяют только без сети: её замок переписывается на ходу.
        (cached, _) => cached,
    };
    match whole {
        Ok(metadata) => Ok((metadata, Graph::EveryPlatform)),
        Err(error) => {
            let host = host_triple()?;
            let filter = ["--filter-platform", &host];
            match metadata(root, lockfile, Source::Cached, &filter) {
                Ok(metadata) => Ok((metadata, Graph::HostOnly)),
                // Не в сети дело (манифест, замок): называем исходную причину.
                Err(_) => Err(error),
            }
        }
    }
}

fn metadata(root: &Path, lockfile: Lockfile, source: Source, extra: &[&str]) -> Result<Value> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let mut command = Command::new(cargo);
    command
        .current_dir(root)
        // Все признаки: необязательная зависимость тоже не должна протащить запрещённое.
        .args(["metadata", "--format-version", "1", "--all-features"])
        .args(extra);
    if lockfile == Lockfile::MustMatch {
        command.arg("--locked");
    }
    if matches!(source, Source::Cached) {
        command.arg("--offline");
    }
    let output = command.output().context("не запустился cargo metadata")?;
    if !output.status.success() {
        bail!(
            "cargo metadata: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(serde_json::from_slice(&output.stdout)?)
}

/// Тройка этой системы, как её называет компилятор.
fn host_triple() -> Result<String> {
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(rustc)
        .arg("-vV")
        .output()
        .context("не запустился rustc -vV")?;
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .map(str::to_owned)
        .context("rustc -vV не назвал свою систему")
}

fn rule(name: &str) -> Option<&'static Rule> {
    RULES.iter().find(|rule| rule.name == name)
}

fn matches_any(groups: &[&[&str]], name: &str) -> bool {
    groups
        .iter()
        .flat_map(|group| group.iter())
        .any(|pattern| match pattern.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *pattern,
        })
}
