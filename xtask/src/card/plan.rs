//! Какие проверки запускать на карте. Списки репозитория называют тест по файлу (`tests/ignored.txt`) или по пакету
//! (`ci-unverified.txt`), а запускать надо имя внутри тестовой программы — здесь одно переводят в другое. Строка, которой
//! не нашлось теста, останавливает всё: молча пропущенная проверка хуже красной.

use crate::{suites::Program, unverified::Unverified};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    path::{Path, PathBuf},
    process::Command,
};

pub const IGNORED_LIST: &str = "tests/ignored.txt";

/// Тестовая программа и то, что в ней лежит.
pub struct Binary {
    pub package: String,
    pub target: String,
    pub is_unit_test: bool,
    pub executable: PathBuf,
    pub folder: PathBuf,
    /// Все тесты программы, включая выключенные.
    pub tests: Vec<String>,
    pub ignored: BTreeSet<String>,
}

/// Оба списка репозитория текстом.
pub struct Lists<'a> {
    pub ignored: &'a str,
    pub unverified: &'a str,
}

/// Одна проверка — один запуск одной программы с одним именем.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// `пакет::тест`, как в списках и в итоге.
    pub name: String,
    pub executable: PathBuf,
    pub folder: PathBuf,
    pub test: String,
    pub is_ignored: bool,
}

#[derive(Default)]
pub struct Plan {
    pub checks: Vec<Check>,
    /// Выключенные тесты, которые эта команда не запускает, с причинами.
    pub skipped: Vec<(String, String)>,
}

impl Plan {
    pub fn shown(&self) -> String {
        let mut text = format!("Проверок на карте: {}\n", self.checks.len());
        for check in &self.checks {
            let _ = writeln!(text, "  {}", check.name);
        }
        let _ = writeln!(text, "Не запускаются этой командой: {}", self.skipped.len());
        for (name, why) in &self.skipped {
            let _ = writeln!(text, "  {name} — {why}");
        }
        text
    }
}

/// Спрашивает у каждой программы её тесты. Только `--list`: ни один тест не исполняется.
pub fn binaries(programs: &[Program]) -> Result<Vec<Binary>> {
    programs
        .iter()
        .map(|program| {
            Ok(Binary {
                package: program.package.clone(),
                target: program.target.clone(),
                is_unit_test: program.is_unit_test,
                executable: program.executable.clone(),
                folder: program.folder.clone(),
                tests: listed(program, &[])?,
                ignored: listed(program, &["--ignored"])?.into_iter().collect(),
            })
        })
        .collect()
}

fn listed(program: &Program, more: &[&str]) -> Result<Vec<String>> {
    let output = Command::new(&program.executable)
        .current_dir(&program.folder)
        .args(["--list", "--format", "terse"])
        .args(more)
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

/// Сперва обычные проверки из списка непроверенных в CI, потом кодирующие: те могут повесить карту, и всё остальное к этому
/// времени уже должно быть проверено.
pub fn make(
    root: &Path,
    binaries: &[Binary],
    lists: &Lists<'_>,
    card_reasons: &[&str],
) -> Result<Plan> {
    let mut plan = Plan::default();
    let mut taken = BTreeSet::new();
    let mut take = |plan: &mut Plan, binary: &Binary, test: &str| {
        if taken.insert((binary.executable.clone(), test.to_owned())) {
            plan.checks.push(Check {
                name: format!("{}::{test}", binary.package),
                executable: binary.executable.clone(),
                folder: binary.folder.clone(),
                test: test.to_owned(),
                is_ignored: binary.ignored.contains(test),
            });
        }
    };
    // Разбор заодно проверяет строки списка, как это делает прогон CI.
    Unverified::parse(lists.unverified)?;
    for line in entries(lists.unverified) {
        let name = line.0;
        let (package, wanted) = name
            .split_once("::")
            .with_context(|| format!("в списке непроверенного строка без пакета: {name}"))?;
        let mut is_found = false;
        for binary in binaries.iter().filter(|binary| binary.package == package) {
            for test in &binary.tests {
                let fits = match wanted.strip_suffix('*') {
                    Some(start) => test.starts_with(start),
                    None => test == wanted,
                };
                if fits {
                    is_found = true;
                    // Выключенные берутся только по своему списку: там сказано, почему они выключены.
                    if !binary.ignored.contains(test) {
                        take(&mut plan, binary, test);
                    }
                }
            }
        }
        if !is_found {
            bail!("теста {name} нет ни в одной программе: строка списка непроверенного устарела");
        }
    }
    for (entry, reason) in entries(lists.ignored) {
        if !card_reasons.iter().any(|start| reason.starts_with(start)) {
            plan.skipped.push((entry.to_owned(), reason.to_owned()));
            continue;
        }
        let found = resolve(root, binaries, entry);
        if found.is_empty() {
            bail!("выключенный тест {entry} не нашёлся ни в одной тестовой программе");
        }
        for (binary, test) in found {
            take(&mut plan, binary, test);
        }
    }
    Ok(plan)
}

/// Пары «тест | причина» списка без пустых строк и пояснений.
pub fn entries(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split(" | ");
            let test = fields.next().unwrap_or_default().trim();
            // Второе поле — причина в списке выключенных; в списке непроверенного там вид, и он здесь не нужен.
            (test, fields.next().unwrap_or_default().trim())
        })
}

/// Выключенные тесты, о которых говорит строка `файл::модуль::тест`. `$name` вместо теста — все выключенные этого файла.
fn resolve<'a>(root: &Path, binaries: &'a [Binary], entry: &str) -> Vec<(&'a Binary, &'a str)> {
    let Some((file, inside)) = entry.split_once(".rs::") else {
        return Vec::new();
    };
    let parts: Vec<&str> = file.split('/').collect();
    let (folder, parts) = match parts.as_slice() {
        ["crates", name, rest @ ..] => (root.join("crates").join(name), rest),
        rest => (root.to_path_buf(), rest),
    };
    let (is_unit_test, target, modules) = match parts {
        ["tests", target, rest @ ..] => (false, Some(*target), rest),
        ["src", rest @ ..] => (true, None, rest),
        _ => return Vec::new(),
    };
    let modules: Vec<&str> = modules
        .iter()
        .copied()
        .filter(|part| !matches!(*part, "mod" | "lib" | "main"))
        .collect();
    let mut wanted: Vec<&str> = modules.clone();
    wanted.extend(inside.split("::"));
    let is_every = wanted.last().is_some_and(|last| last.starts_with('$'));
    if is_every {
        wanted.pop();
    }
    let wanted = wanted.join("::");
    let chosen: Vec<&Binary> = binaries
        .iter()
        .filter(|binary| binary.folder == folder && binary.is_unit_test == is_unit_test)
        .filter(|binary| target.is_none_or(|target| binary.target == target))
        .collect();
    let fits = |test: &str| {
        if is_every {
            test.strip_prefix(&wanted)
                .is_some_and(|rest| rest.starts_with("::"))
        } else {
            test == wanted
        }
    };
    let ignored = |fits: &dyn Fn(&str) -> bool| -> Vec<(&'a Binary, &'a str)> {
        let each = chosen.iter().copied();
        each.flat_map(|binary| {
            binary
                .ignored
                .iter()
                .map(move |test| (binary, test.as_str()))
        })
        .filter(|(_, test)| fits(test))
        .collect()
    };
    let exact = ignored(&fits);
    if !exact.is_empty() || is_every {
        return exact;
    }
    // Модуль подключён не по имени файла (`#[path]`): ищем по самому имени теста, и только если оно одно.
    let name = inside.rsplit("::").next().unwrap_or(inside);
    let by_name = ignored(&|test| test.rsplit("::").next() == Some(name));
    if by_name.len() == 1 {
        by_name
    } else {
        Vec::new()
    }
}
