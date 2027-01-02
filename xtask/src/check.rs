//! Профили проверки: какие шаги и в каком порядке.

use crate::{
    architecture::{
        self, Lockfile,
        crates::{Graph, Reach},
    },
    card,
    language::{self, Purpose},
    selftest,
    suites::{self, Parallel, VideoBlock},
    tree::Snapshot,
};
use anyhow::{Context, Result, bail};
use std::{ffi::OsStr, num::NonZeroUsize, path::Path, process::Command, time::Duration};

pub enum Profile {
    /// Локально, с настоящей видеокартой: ни одной поблажки.
    Full,
    /// Формат и архитектура: приложение не собирается.
    Fast,
    /// Всё на программной видеокарте; тесты, которым нужен видеоблок, названы списком.
    CiLinux,
    /// Переносимые крейты этой системы.
    Portable,
    /// Переносимые крейты под мобильную цель, только проверка типов.
    Mobile { target: String },
    /// Только проверки, которым нужны настоящая карта и её кодер, по одной.
    Card {
        purpose: card::Purpose,
        limit: Duration,
    },
}

pub struct Request {
    pub profile: Profile,
    pub jobs: NonZeroUsize,
    pub app_parts: NonZeroUsize,
}

pub fn run(root: &Path, request: &Request) -> Result<()> {
    match &request.profile {
        Profile::Full => whole(root, request, VideoBlock::Present),
        Profile::CiLinux => whole(root, request, VideoBlock::Absent),
        Profile::Fast => static_checks(root),
        Profile::Portable => portable(root),
        Profile::Mobile { target } => mobile(root, target),
        Profile::Card { purpose, limit } => card::run(root, *purpose, *limit),
    }?;
    if !matches!(
        request.profile,
        Profile::Card {
            purpose: card::Purpose::Show,
            ..
        }
    ) {
        println!("\nвсё зелёное");
    }
    Ok(())
}

fn whole(root: &Path, request: &Request, video_block: VideoBlock) -> Result<()> {
    static_checks(root)?;
    // Правила стерегут код, пока узнают его: переехал владелец, и правило молчит, хотя выглядит зелёным.
    selftest::run(root)?;
    // Он зовёт систему, которая бывает только в Linux.
    if cfg!(target_os = "linux") {
        budgets_tool(root)?;
    }
    language::run(root, Purpose::Compare)?;
    let lint = ["clippy", "--workspace", "--locked"];
    cargo(root, lint, &["--all-targets", "--", "-D", "warnings"])?;
    // Тесты включают признаки чтения видеопамяти и прячут мёртвый код обычной сборки.
    cargo(root, lint, &["--", "-D", "warnings"])?;
    // Нужны настоящие именованные каналы и права файлов, а на чужой машине это ещё и слишком долго.
    if cfg!(target_os = "linux") && matches!(video_block, VideoBlock::Present) {
        every_fault(root)?;
    }
    let parallel = Parallel {
        jobs: request.jobs,
        app_parts: request.app_parts,
        video_block,
    };
    keeping_tree_clean(root, || suites::run(root, &parallel))
}

/// Полный перебор сбоев диска под сохранением: каждое обращение и каждый сбой. В обычном прогоне долгие сбои достаются не каждому.
fn every_fault(root: &Path) -> Result<()> {
    println!("\n==> FASTICREATOR_FAULT=Every cargo test every_fault");
    let status = Command::new("cargo")
        .current_dir(root)
        .env("FASTICREATOR_FAULT", "Every")
        .args(["test", "--locked", "--bin", "fasticreator", "every_fault"])
        .status()
        .context("не запустился cargo test every_fault")?;
    if !status.success() {
        bail!("перебор сбоев диска: {status}");
    }
    Ok(())
}

/// Быстрые проверки идут все, даже если первая упала: они дешёвые.
fn static_checks(root: &Path) -> Result<()> {
    let rules = source_rules(root);
    let inventory = inventory(root);
    rules.and(inventory)
}

fn source_rules(root: &Path) -> Result<()> {
    let format = cargo(root, ["fmt", "--all"], &["--check"]);
    let rules = architecture_rules(root);
    format.and(rules)
}

/// Инвентарь возможностей не ссылается на то, чего нет, и знает о каждом входе программы.
fn inventory(root: &Path) -> Result<()> {
    const SCRIPT: &str = "tools/coverage_check.py";
    println!("\n==> python3 {SCRIPT}");
    let status = Command::new("python3")
        .current_dir(root)
        .arg(SCRIPT)
        .status()
        .with_context(|| format!("не запустился python3 {SCRIPT}"))?;
    if !status.success() {
        bail!("инвентарь возможностей: {status}");
    }
    Ok(())
}

/// Инструмент, который доказывает бюджеты, сам обязан видеть замедление и не выдумывать его.
fn budgets_tool(root: &Path) -> Result<()> {
    const TOOL: &str = "tools/budgets";
    println!("\n==> проверки {TOOL}");
    let folder = format!("{TOOL}/tests");
    let status = Command::new("python3")
        .current_dir(root)
        .args([
            "-B", "-m", "unittest", "discover", "-s", &folder, "-t", TOOL,
        ])
        .status()
        .with_context(|| format!("не запустились проверки {TOOL}"))?;
    if !status.success() {
        bail!("инструмент бюджетов: {status}");
    }
    Ok(())
}

fn architecture_rules(root: &Path) -> Result<()> {
    println!("\n==> правила архитектуры");
    let report = architecture::check(root, Lockfile::MustMatch)?;
    if report.graph == Graph::HostOnly {
        println!("{}", architecture::HOST_ONLY_NOTE);
    }
    if !report.waiting_crates.is_empty() {
        println!("правила ждут крейты: {}", report.waiting_crates.join(", "));
    }
    for problem in &report.problems {
        eprintln!("{problem}");
    }
    if !report.problems.is_empty() {
        bail!("нарушений архитектуры: {}", report.problems.len());
    }
    println!("нарушений сверх списка исключений нет");
    Ok(())
}

fn portable(root: &Path) -> Result<()> {
    // Инвентарь от системы не зависит: его сверяют там, где собирают всё.
    source_rules(root)?;
    language::run(root, Purpose::Compare)?;
    let workspace = architecture::crates::Workspace::read(root, Lockfile::MustMatch)?;
    let windows = cfg!(target_os = "windows");
    let linux = cfg!(target_os = "linux");
    let here = workspace.built_on(|reach| match reach {
        Reach::Mobile | Reach::Desktop | Reach::DesktopLibraryOutsideLinux => true,
        Reach::Unix => !windows,
        Reach::Linux => false,
    });
    let (libraries, complete): (Vec<_>, Vec<_>) = here
        .into_iter()
        .partition(|(_, reach)| !linux && *reach == Reach::DesktopLibraryOutsideLinux);
    let complete = packages(complete.iter().map(|(name, _)| *name));
    let libraries = packages(libraries.iter().map(|(name, _)| *name));
    keeping_tree_clean(root, || {
        if !complete.is_empty() {
            let lint = ["clippy", "--locked"];
            cargo(
                root,
                lint,
                &with(&complete, &["--all-targets", "--", "-D", "warnings"]),
            )?;
            cargo(root, lint, &with(&complete, &["--", "-D", "warnings"]))?;
            // Проверки запускают примеры как чужие программы, а `test --all-targets` собирает их только в тестовом виде.
            cargo(
                root,
                ["build", "--locked"],
                &with(&complete, &["--examples"]),
            )?;
            // До конца, даже если крейт упал: на чужой системе каждый прогон идёт долго, и ошибки нужны сразу все.
            cargo(
                root,
                ["test", "--locked", "--no-fail-fast"],
                &with(&complete, &["--all-targets"]),
            )?;
        }
        if !libraries.is_empty() {
            let only = with(&libraries, &["--lib"]);
            cargo(
                root,
                ["clippy", "--locked"],
                &with(&only, &["--", "-D", "warnings"]),
            )?;
            cargo(root, ["test", "--locked", "--no-fail-fast"], &only)?;
        }
        Ok(())
    })
}

fn mobile(root: &Path, target: &str) -> Result<()> {
    architecture_rules(root)?;
    let workspace = architecture::crates::Workspace::read(root, Lockfile::MustMatch)?;
    let pure = workspace
        .built_on(|reach| matches!(reach, Reach::Mobile | Reach::DesktopLibraryOutsideLinux));
    let pure = packages(pure.iter().map(|(name, _)| *name));
    if pure.is_empty() {
        bail!("под мобильные цели нечего проверять: таблица крейтов пуста");
    }
    cargo(
        root,
        ["check", "--locked"],
        &with(&pure, &["--target", target]),
    )
}

fn packages<'a>(names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    names.flat_map(|name| ["-p", name]).collect()
}

fn with<'a>(first: &[&'a str], then: &[&'a str]) -> Vec<&'a str> {
    [first, then].concat()
}

/// Прогон тестов не должен менять репозиторий: ни эталоны, ни замок, ни случайные файлы.
fn keeping_tree_clean(root: &Path, tests: impl FnOnce() -> Result<()>) -> Result<()> {
    let before = Snapshot::take(root)?;
    let outcome = tests();
    println!("\n==> дерево после тестов");
    let after = Snapshot::take(root)?;
    for picture in after.new_rejected(&before) {
        println!("не совпало с эталоном, посмотрите: {picture}");
    }
    let clean = after.same_as(&before);
    if let Err(error) = &clean {
        eprintln!("{error:#}");
    }
    outcome.and(clean)
}

pub fn cargo_program() -> std::ffi::OsString {
    std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into())
}

pub fn cargo<const N: usize>(root: &Path, head: [&str; N], tail: &[&str]) -> Result<()> {
    let arguments: Vec<&OsStr> = head.iter().chain(tail).map(OsStr::new).collect();
    let shown: Vec<_> = arguments
        .iter()
        .map(|part| part.to_string_lossy())
        .collect();
    let shown = format!("cargo {}", shown.join(" "));
    println!("\n==> {shown}");
    let status = Command::new(cargo_program())
        .current_dir(root)
        .args(arguments)
        .status()
        .with_context(|| format!("не запустился {shown}"))?;
    if !status.success() {
        bail!("{shown}: {status}");
    }
    Ok(())
}
