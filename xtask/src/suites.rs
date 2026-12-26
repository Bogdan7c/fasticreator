//! Тесты всего репозитория: одна сборка, потом тестовые программы идут одновременно. Большая программа
//! приложения делится по модулям на несколько процессов. `--ignored` не передаётся никогда.

use crate::{
    architecture::{Lockfile, crates::Workspace},
    check::cargo_program,
};
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, PoisonError},
    thread,
};

/// Тесты, которым нужен видеоблок: на программной видеокарте они падают и в CI не проверяются.
const UNVERIFIED: &str = "tests/architecture/no-video-block.txt";

#[derive(Clone, Copy)]
pub enum VideoBlock {
    /// Настоящая машина: любое падение — ошибка.
    Present,
    /// CI: падения из списка названы и прощены, прошедший тест из списка — ошибка.
    Absent,
}

pub struct Parallel {
    pub jobs: NonZeroUsize,
    pub app_parts: NonZeroUsize,
    pub video_block: VideoBlock,
}

struct Program {
    package: String,
    target: String,
    executable: PathBuf,
    folder: PathBuf,
    /// Программа приложения: самая большая, делится на части.
    is_application: bool,
}

struct Job<'a> {
    program: &'a Program,
    name: String,
    /// Пусто — все тесты программы.
    tests: Vec<String>,
}

#[derive(Default)]
struct Outcome {
    complaints: Vec<String>,
    /// Упавшие и прощённые, `пакет::тест`.
    unverified: BTreeSet<String>,
}

pub fn run(root: &Path, parallel: &Parallel) -> Result<()> {
    let tolerated = match parallel.video_block {
        VideoBlock::Present => BTreeSet::new(),
        VideoBlock::Absent => read_unverified(root)?,
    };
    let programs = build(root)?;
    let mut jobs = VecDeque::new();
    let mut known = BTreeSet::new();
    for program in &programs {
        let name = format!("{} ({})", program.package, program.target);
        let split = program.is_application && parallel.app_parts.get() > 1;
        // Имена нужны, чтобы поделить программу и чтобы отличить прошедший тест из списка от пропавшего.
        let tests = if split || !tolerated.is_empty() {
            list(program)?
        } else {
            Vec::new()
        };
        known.extend(tests.iter().map(|test| full_name(program, test)));
        if !split {
            jobs.push_back(Job {
                program,
                name,
                tests: Vec::new(),
            });
            continue;
        }
        let parts = divide(tests, parallel.app_parts);
        let count = parts.len();
        for (number, tests) in (1..).zip(parts) {
            jobs.push_back(Job {
                program,
                name: format!("{name}, часть {number} из {count}"),
                tests,
            });
        }
    }
    println!(
        "\n==> тесты: {} запусков, одновременно {}",
        jobs.len(),
        parallel.jobs
    );
    let queue = Mutex::new(jobs);
    let outcome = Mutex::new(Outcome::default());
    thread::scope(|scope| {
        for _ in 0..parallel.jobs.get() {
            scope.spawn(|| {
                loop {
                    let next = queue
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .pop_front();
                    let Some(job) = next else {
                        break;
                    };
                    execute(&job, &tolerated, &outcome);
                }
            });
        }
    });
    let mut outcome = outcome.into_inner().unwrap_or_else(PoisonError::into_inner);
    for stale in tolerated.difference(&outcome.unverified) {
        outcome.complaints.push(if known.contains(stale) {
            format!("{UNVERIFIED}: тест {stale} прошёл — удалите строку")
        } else {
            format!("{UNVERIFIED}: теста {stale} нет — удалите строку")
        });
    }
    if !outcome.unverified.is_empty() {
        println!(
            "\nНЕ ПРОВЕРЕНО без видеоблока ({}), список в {UNVERIFIED}:",
            outcome.unverified.len()
        );
        for test in &outcome.unverified {
            println!("  {test}");
        }
    }
    if !outcome.complaints.is_empty() {
        bail!("тесты не прошли:\n{}", outcome.complaints.join("\n"));
    }
    Ok(())
}

/// Собирает все тестовые программы и читает из сообщений cargo, где они лежат.
fn build(root: &Path) -> Result<Vec<Program>> {
    println!("\n==> сборка тестов");
    let output = Command::new(cargo_program())
        .current_dir(root)
        .args([
            "test",
            "--workspace",
            "--all-targets",
            "--locked",
            "--no-run",
        ])
        .arg("--message-format=json-render-diagnostics")
        .stderr(Stdio::inherit())
        .output()
        .context("не запустился cargo test --no-run")?;
    if !output.status.success() {
        bail!("тесты не собрались: {}", output.status);
    }
    let workspace = Workspace::read(root, Lockfile::MustMatch)?;
    let mut programs = Vec::new();
    for line in String::from_utf8(output.stdout)?.lines() {
        let message: Value = serde_json::from_str(line)?;
        let is_test =
            message["reason"] == "compiler-artifact" && message["profile"]["test"] == true;
        let Some(executable) = message["executable"].as_str().filter(|_| is_test) else {
            continue;
        };
        let manifest = message["manifest_path"]
            .as_str()
            .context("в сообщении cargo нет manifest_path")?;
        let folder = Path::new(manifest)
            .parent()
            .context("у манифеста нет папки")?;
        let package = workspace
            .members
            .iter()
            .find(|member| member.folder == folder)
            .with_context(|| format!("{} не из этого репозитория", folder.display()))?;
        let target = &message["target"];
        let is_binary = target["kind"]
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"));
        programs.push(Program {
            package: package.name.clone(),
            target: target["name"].as_str().unwrap_or("?").to_owned(),
            executable: executable.into(),
            is_application: folder == root && is_binary,
            folder: folder.to_path_buf(),
        });
    }
    if programs.is_empty() {
        bail!("cargo не назвал ни одной тестовой программы");
    }
    Ok(programs)
}

/// Как cargo запускает тестовую программу: из папки пакета.
fn command(program: &Program) -> Command {
    let mut command = Command::new(&program.executable);
    command
        .current_dir(&program.folder)
        .env("CARGO_MANIFEST_DIR", &program.folder);
    command
}

fn list(program: &Program) -> Result<Vec<String>> {
    let output = command(program)
        .args(["--list", "--format", "terse"])
        .output()
        .with_context(|| format!("не запустился {}", program.executable.display()))?;
    if !output.status.success() {
        bail!("{} --list: {}", program.executable.display(), output.status);
    }
    Ok(String::from_utf8(output.stdout)?
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
        .map(str::to_owned)
        .collect())
}

/// Делит тесты на части близкого размера, не разрывая верхний модуль: его тесты делят общие замки.
fn divide(tests: Vec<String>, parts: NonZeroUsize) -> Vec<Vec<String>> {
    let mut modules: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for test in tests {
        let module = test.split("::").next().unwrap_or_default().to_owned();
        modules.entry(module).or_default().push(test);
    }
    let mut modules: Vec<Vec<String>> = modules.into_values().collect();
    modules.sort_by_key(|tests| std::cmp::Reverse(tests.len()));
    let mut divided = vec![Vec::new(); parts.get()];
    for tests in modules {
        if let Some(smallest) = divided.iter_mut().min_by_key(|part| part.len()) {
            smallest.extend(tests);
        }
    }
    // Пустая часть запустила бы все тесты ещё раз.
    divided.retain(|part| !part.is_empty());
    divided
}

fn full_name(program: &Program, test: &str) -> String {
    format!("{}::{test}", program.package)
}

fn execute(job: &Job<'_>, tolerated: &BTreeSet<String>, outcome: &Mutex<Outcome>) {
    let mut command = command(job.program);
    if !job.tests.is_empty() {
        command.arg("--exact").args(&job.tests);
    }
    let result = command.output();
    let mut outcome = outcome.lock().unwrap_or_else(PoisonError::into_inner);
    let output = match result {
        Ok(output) => output,
        Err(error) => {
            outcome
                .complaints
                .push(format!("{}: не запустился: {error}", job.name));
            return;
        }
    };
    let printed = String::from_utf8_lossy(&output.stdout);
    let summary = printed
        .lines()
        .rfind(|line| line.starts_with("test result:"))
        .unwrap_or("итога нет: программа оборвалась");
    println!("{}: {summary}", job.name);
    if output.status.success() {
        return;
    }
    let failed: Vec<String> = failed_tests(&printed)
        .map(|test| full_name(job.program, test))
        .collect();
    // Прощаются только названные тесты и только когда программа дошла до итога.
    let all_known = !failed.is_empty()
        && summary.contains(&format!(" {} failed", failed.len()))
        && failed.iter().all(|test| tolerated.contains(test));
    if all_known {
        outcome.unverified.extend(failed);
        return;
    }
    println!("{printed}{}", String::from_utf8_lossy(&output.stderr));
    outcome
        .complaints
        .push(format!("{}: {}", job.name, output.status));
    outcome
        .unverified
        .extend(failed.into_iter().filter(|test| tolerated.contains(test)));
}

/// Имена из строк `test <имя> ... FAILED`.
fn failed_tests(printed: &str) -> impl Iterator<Item = &str> {
    printed.lines().filter_map(|line| {
        let name = line.strip_prefix("test ")?.strip_suffix(" ... FAILED")?;
        Some(name.strip_suffix(" - should panic").unwrap_or(name))
    })
}

fn read_unverified(root: &Path) -> Result<BTreeSet<String>> {
    let text = fs::read_to_string(root.join(UNVERIFIED))
        .with_context(|| format!("не читается {UNVERIFIED}"))?;
    let mut tests = BTreeSet::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((test, reason)) = line.split_once(" | ") else {
            bail!("{UNVERIFIED}: строка без причины: {line}");
        };
        if reason.trim().is_empty() {
            bail!("{UNVERIFIED}: пустая причина: {line}");
        }
        tests.insert(test.to_owned());
    }
    Ok(tests)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_tests_are_divided_without_losses_or_repeats() {
        let tests: Vec<String> = ["app::a", "app::b", "app::c", "model::d", "ui::e", "root"]
            .map(str::to_owned)
            .to_vec();
        let parts = divide(tests.clone(), NonZeroUsize::new(3).unwrap());
        assert_eq!(parts.len(), 3);
        let mut together: Vec<String> = parts.concat();
        together.sort();
        let mut wanted = tests;
        wanted.sort();
        assert_eq!(together, wanted);
        assert!(parts.iter().any(|part| part.len() == 3), "{parts:?}");
    }

    #[test]
    fn more_parts_than_modules_leave_no_empty_run() {
        let parts = divide(vec!["app::a".to_owned()], NonZeroUsize::new(4).unwrap());
        assert_eq!(parts, [["app::a"]]);
    }
}
