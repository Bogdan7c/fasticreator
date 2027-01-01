//! Тесты всего репозитория: одна сборка, потом тестовые программы идут одновременно. Большая программа
//! приложения и проверки движка делятся по модулям на несколько процессов. `--ignored` не передаётся никогда.

use crate::{
    architecture::{Lockfile, crates::Workspace},
    card::plan::{IGNORED_LIST, entries},
    check::{cargo, cargo_program},
    unverified::{Kind, LIST, Unverified},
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

/// После приложения больше всего проверок у движка: раньше они были его частью.
const ENGINE: &str = "engine";

/// Так проверка говорит, что проверить ей было нечем (нет шрифта, устройства): строка идёт прямо в поток ошибок, мимо
/// захвата libtest, и попадает в список «НЕ ПРОВЕРЕНО», даже когда сама проверка зелёная.
pub const UNVERIFIED_MARK: &str = "НЕ ПРОВЕРЕНО: ";

#[derive(Clone, Copy)]
pub enum VideoBlock {
    /// Настоящая машина: любое падение — ошибка.
    Present,
    /// CI: падения из списка `ci-unverified.txt` названы и прощены, прошедший тест из списка — ошибка.
    Absent,
}

pub struct Parallel {
    pub jobs: NonZeroUsize,
    pub app_parts: NonZeroUsize,
    pub video_block: VideoBlock,
}

pub struct Program {
    pub package: String,
    pub target: String,
    pub executable: PathBuf,
    pub folder: PathBuf,
    /// Проверки внутри программы или библиотеки, а не из `tests/`.
    pub is_unit_test: bool,
    /// Одна из самых больших: делится на части.
    is_large: bool,
}

struct Job<'a> {
    program: &'a Program,
    name: String,
    /// Пусто — все тесты программы.
    tests: Vec<String>,
}

#[derive(Default)]
struct Outcome<'a> {
    complaints: Vec<String>,
    /// Упавшие и прощённые, `пакет::тест`.
    forgiven: BTreeSet<String>,
    /// Что перезапустить в одиночку: программа и имя теста в ней.
    retries: Vec<(&'a Program, String)>,
    /// Какая-то программа не дошла до итога: судить по ней, что прошло, нельзя.
    is_cut_short: bool,
    /// Что проверки сами назвали непроверенным: строка после [`UNVERIFIED_MARK`].
    said: BTreeSet<String>,
}

pub fn run(root: &Path, parallel: &Parallel) -> Result<()> {
    let unverified = match parallel.video_block {
        VideoBlock::Present => Unverified::default(),
        VideoBlock::Absent => Unverified::parse(
            &fs::read_to_string(root.join(LIST)).with_context(|| format!("не читается {LIST}"))?,
        )?,
    };
    let list = fs::read_to_string(root.join(IGNORED_LIST))
        .with_context(|| format!("не читается {IGNORED_LIST}"))?;
    let programs = build(root)?;
    let verdict = execute_all(&programs, parallel, &unverified);
    println!("{}", switched_off(&list));
    verdict
}

/// Выключенные проверки прогон не запускает. Их число называют в итоге, чтобы зелёный прогон не читался как «проверено всё».
fn switched_off(list: &str) -> String {
    format!(
        "\nНЕ ЗАПУСКАЛИСЬ: выключенных проверок {}, причины в {IGNORED_LIST}. Те из них, что проверяют кодер видеокарты, \
         идут командой `cargo xtask check --card`.",
        entries(list).count()
    )
}

fn execute_all(programs: &[Program], parallel: &Parallel, unverified: &Unverified) -> Result<()> {
    let mut jobs = VecDeque::new();
    let mut known = BTreeSet::new();
    for program in programs {
        let name = format!("{} ({})", program.package, program.target);
        let split = program.is_large && parallel.app_parts.get() > 1;
        // Имена нужны, чтобы поделить программу и чтобы отличить прошедший тест из списка от пропавшего.
        let tests = if split || !unverified.is_empty() {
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
                    execute(&job, unverified, &outcome);
                }
            });
        }
    });
    let mut outcome = outcome.into_inner().unwrap_or_else(PoisonError::into_inner);
    for (program, test) in std::mem::take(&mut outcome.retries) {
        retry_alone(program, &test, &mut outcome.complaints);
    }
    if !outcome.is_cut_short {
        outcome
            .complaints
            .extend(unverified.stale(&outcome.forgiven, &known));
    }
    let unproven = unverified.unproven().filter(|test| known.contains(*test));
    outcome.forgiven.extend(unproven.map(str::to_owned));
    if !outcome.forgiven.is_empty() {
        println!(
            "\nНЕ ПРОВЕРЕНО на этой машине ({}), список в {LIST}:",
            outcome.forgiven.len()
        );
        for test in &outcome.forgiven {
            let kind = unverified.kind(test).map_or("", Kind::name);
            println!("  [{kind}] {test}");
        }
    }
    if !outcome.said.is_empty() {
        println!(
            "\nНЕ ПРОВЕРЕНО: проверкам было нечем проверить ({}):",
            outcome.said.len()
        );
        for why in &outcome.said {
            println!("  {why}");
        }
    }
    if !outcome.complaints.is_empty() {
        bail!("тесты не прошли:\n{}", outcome.complaints.join("\n"));
    }
    Ok(())
}

/// Собирает все тестовые программы и читает из сообщений cargo, где они лежат.
pub fn build(root: &Path) -> Result<Vec<Program>> {
    // Проверки запускают примеры как чужие программы, а `test --all-targets` собирает их только в тестовом виде.
    cargo(
        root,
        ["build", "--workspace", "--examples", "--locked"],
        &[],
    )?;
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
        let is_unit_test = target["kind"]
            .as_array()
            .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin" || kind == "lib"));
        programs.push(Program {
            package: package.name.clone(),
            target: target["name"].as_str().unwrap_or("?").to_owned(),
            executable: executable.into(),
            is_large: (folder == root || package.name == ENGINE) && is_unit_test,
            is_unit_test,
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

fn execute<'a>(job: &Job<'a>, unverified: &Unverified, outcome: &Mutex<Outcome<'a>>) {
    let mut command = command(job.program);
    if !job.tests.is_empty() {
        command.arg("--exact").args(&job.tests);
    }
    let result = command.output();
    let mut outcome = outcome.lock().unwrap_or_else(PoisonError::into_inner);
    let output = match result {
        Ok(output) => output,
        Err(error) => {
            outcome.is_cut_short = true;
            outcome
                .complaints
                .push(format!("{}: не запустился: {error}", job.name));
            return;
        }
    };
    let printed = String::from_utf8_lossy(&output.stdout);
    let summary = summary(&printed);
    println!("{}: {summary}", job.name);
    outcome
        .said
        .extend(said_unverified(&String::from_utf8_lossy(&output.stderr)));
    if output.status.success() {
        return;
    }
    let failed = failed_tests(&printed);
    // Разбирать по списку можно только программу, дошедшую до итога: иначе падение не в тесте.
    let is_complete = !failed.is_empty() && summary.contains(&format!(" {} failed", failed.len()));
    let mut unexpected = Vec::new();
    if is_complete {
        for test in failed {
            let name = full_name(job.program, test);
            match unverified.kind(&name) {
                Some(kind) if kind.is_forgiven() => {
                    outcome.forgiven.insert(name);
                }
                Some(_) => outcome.retries.push((job.program, test.to_owned())),
                None => unexpected.push(name),
            }
        }
    } else {
        outcome.is_cut_short = true;
    }
    if is_complete && unexpected.is_empty() {
        return;
    }
    println!("{printed}{}", String::from_utf8_lossy(&output.stderr));
    // Итог называет сам тест: в длинном журнале CI он теряется среди прощённых падений.
    if unexpected.is_empty() {
        outcome
            .complaints
            .push(format!("{}: {}", job.name, output.status));
    }
    let complaints = unexpected
        .into_iter()
        .map(|test| format!("{}: не прошёл {test}", job.name));
    outcome.complaints.extend(complaints);
}

/// Тест «под нагрузкой» идёт один, когда остальные уже кончились, и обязан пройти.
fn retry_alone(program: &Program, test: &str, complaints: &mut Vec<String>) {
    let name = full_name(program, test);
    println!("\n==> ещё раз в одиночку: {name}");
    let output = command(program)
        .args(["--exact", test, "--test-threads", "1"])
        .output();
    match output {
        Ok(output) => {
            let printed = String::from_utf8_lossy(&output.stdout);
            println!("{name}: {}", summary(&printed));
            // Ноль пройденных тоже успех для libtest: имя обязано найтись и пройти.
            if !(output.status.success() && summary(&printed).contains(" 1 passed")) {
                println!("{printed}{}", String::from_utf8_lossy(&output.stderr));
                complaints.push(format!("{name}: не прошёл и в одиночку"));
            }
        }
        Err(error) => complaints.push(format!("{name}: не запустился: {error}")),
    }
}

/// Что проверки назвали непроверенным. Строка могла прийти посреди чужого вывода, поэтому метку ищут везде.
fn said_unverified(printed: &str) -> impl Iterator<Item = String> + '_ {
    let after = |line: &str| {
        line.split_once(UNVERIFIED_MARK)
            .map(|(_, why)| why.to_owned())
    };
    printed.lines().filter_map(after)
}

fn summary(printed: &str) -> &str {
    printed
        .lines()
        .rfind(|line| line.starts_with("test result:"))
        .unwrap_or("итога нет: программа оборвалась")
}

/// Имена из последнего раздела `failures:`: в отличие от строк `... FAILED` его не разрывает
/// посторонний вывод библиотек видеокарты.
fn failed_tests(printed: &str) -> Vec<&str> {
    let lines: Vec<&str> = printed.lines().collect();
    let Some(start) = lines.iter().rposition(|line| *line == "failures:") else {
        return Vec::new();
    };
    lines[start + 1..]
        .iter()
        .map_while(|line| line.strip_prefix("    "))
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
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
    fn a_test_with_nothing_to_check_with_is_heard() {
        let printed = "warning: x\nlibfoo НЕ ПРОВЕРЕНО: лигатуры — нет шрифта\ntest ok";
        let said: Vec<String> = said_unverified(printed).collect();
        assert_eq!(said, ["лигатуры — нет шрифта"]);
    }

    #[test]
    fn switched_off_checks_are_counted_in_the_verdict() {
        let list = "# пояснение\n\na.rs::tests::one | замер\nb.rs::tests::two | кодер видеокарты\n";
        assert!(switched_off(list).contains("выключенных проверок 2,"));
    }

    #[test]
    fn more_parts_than_modules_leave_no_empty_run() {
        let parts = divide(vec!["app::a".to_owned()], NonZeroUsize::new(4).unwrap());
        assert_eq!(parts, [["app::a"]]);
    }
}

/// Запускатель целиком: тестовые программы здесь поддельные, но настоящие процессы с тем же выводом,
/// что у libtest. Подделка — скрипт оболочки, поэтому только Unix.
#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod running_tests {
    use super::*;

    /// Что печатает и чем кончает поддельная программа с тестами `a` и `b`.
    struct Run {
        failed: &'static [&'static str],
        /// Оборваться без итога, как при падении драйвера.
        is_cut: bool,
    }

    const PASSES: Run = Run {
        failed: &[],
        is_cut: false,
    };

    const fn fails(failed: &'static [&'static str]) -> Run {
        Run {
            failed,
            is_cut: false,
        }
    }

    impl Run {
        /// Команды оболочки: то же самое, что вывел бы libtest.
        fn script(&self, total: usize) -> String {
            if self.is_cut {
                return "echo 'running 2 tests'; exit 139".to_owned();
            }
            let passed = total - self.failed.len();
            let mut printed = String::new();
            if !self.failed.is_empty() {
                printed.push_str("failures:\n\nfailures:\n");
                for test in self.failed {
                    printed.push_str(&format!("    {test}\n"));
                }
            }
            let word = if self.failed.is_empty() {
                "ok"
            } else {
                "FAILED"
            };
            printed.push_str(&format!(
                "\ntest result: {word}. {passed} passed; {} failed;\n",
                self.failed.len()
            ));
            let code = if self.failed.is_empty() { 0 } else { 101 };
            format!(
                "printf '%b' '{}'; exit {code}",
                printed.replace('\n', "\\n")
            )
        }
    }

    fn verdict(name: &str, list: &str, together: Run, alone: Run) -> Result<(), String> {
        let folder =
            std::env::temp_dir().join(format!("fasticreator-suites-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let text = format!(
            "#!/bin/sh\nif [ \"$1\" = --list ]; then printf 'a: test\\nb: test\\n'; exit 0; fi\n\
             case \"$*\" in *--test-threads*) {} ;; esac\n{}\n",
            alone.script(1),
            together.script(2)
        );
        let source = folder.join("source.sh");
        let executable = folder.join("program");
        fs::write(&source, text).unwrap();
        // Исполняемый файл пишет посторонний процесс: открытый у нас на запись файл мог бы унаследовать
        // соседний тест, и запуск отказал бы с «файл занят».
        let installed = Command::new("install")
            .args(["-m", "755"])
            .args([&source, &executable])
            .status()
            .unwrap();
        assert!(installed.success());
        let programs = [Program {
            package: "pack".to_owned(),
            target: "fake".to_owned(),
            executable,
            folder: folder.clone(),
            is_unit_test: false,
            is_large: false,
        }];
        let parallel = Parallel {
            jobs: NonZeroUsize::new(2).unwrap(),
            app_parts: NonZeroUsize::new(2).unwrap(),
            video_block: VideoBlock::Absent,
        };
        let unverified = Unverified::parse(list).unwrap();
        let result = execute_all(&programs, &parallel, &unverified);
        fs::remove_dir_all(folder).unwrap();
        result.map_err(|error| error.to_string())
    }

    fn assert_refused(result: Result<(), String>, expected: &str) {
        let error = result.expect_err(expected);
        assert!(error.contains(expected), "{error}");
    }

    const CARD: &str = "pack::a | видеоблок | декодер";
    const SLOW: &str = "pack::a | нагрузка | долго";

    #[test]
    fn only_listed_tests_may_fail() {
        assert_eq!(verdict("clean", "", PASSES, PASSES), Ok(()));
        assert_eq!(verdict("listed", CARD, fails(&["a"]), PASSES), Ok(()));
        assert_refused(
            verdict("new", "", fails(&["a"]), PASSES),
            "pack (fake): не прошёл pack::a",
        );
        // Назван только неожиданный: прощённый сосед увёл бы искать не там.
        let second = verdict("second", CARD, fails(&["a", "b"]), PASSES);
        assert_eq!(
            second,
            Err("тесты не прошли:\npack (fake): не прошёл pack::b".to_owned())
        );
    }

    #[test]
    fn the_list_cannot_fall_behind_the_truth() {
        assert_refused(verdict("passed", CARD, PASSES, PASSES), "pack::a прошёл");
        let gone = "pack::gone | видеоблок | декодер";
        assert_refused(verdict("gone", gone, PASSES, PASSES), "pack::gone нет");
        let gone = "pack::gone | нагрузка | долго";
        assert_refused(verdict("gone-slow", gone, PASSES, PASSES), "pack::gone нет");
    }

    #[test]
    fn a_test_decided_by_chance_may_end_either_way() {
        let chance = "pack::a | случайность | кадр то успевает, то нет";
        assert_eq!(verdict("lucky", chance, PASSES, PASSES), Ok(()));
        assert_eq!(verdict("unlucky", chance, fails(&["a"]), PASSES), Ok(()));
        let sound = "pack::a | звук | нет звуковой карты";
        assert_refused(verdict("heard", sound, PASSES, PASSES), "pack::a прошёл");
    }

    #[test]
    fn a_test_slow_under_load_must_pass_alone() {
        assert_eq!(verdict("calm", SLOW, PASSES, PASSES), Ok(()));
        assert_eq!(verdict("retried", SLOW, fails(&["a"]), PASSES), Ok(()));
        assert_refused(
            verdict("broken", SLOW, fails(&["a"]), fails(&["a"])),
            "не прошёл и в одиночку",
        );
    }

    #[test]
    fn a_program_that_stops_halfway_is_never_forgiven() {
        let cut = Run {
            failed: &[],
            is_cut: true,
        };
        assert_refused(verdict("cut", CARD, cut, PASSES), "pack (fake)");
    }
}
