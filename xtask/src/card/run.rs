//! Сам прогон: по одной проверке, каждая своим процессом, до первой беды.

use super::{
    machine::Machine,
    plan::{Check, Plan},
};
use crate::suites::UNVERIFIED_MARK;
use anyhow::{Context, Result, bail};
use std::{
    fs::{self, File},
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// Как часто смотреть, не кончилась ли проверка.
const GLANCE: Duration = Duration::from_millis(100);
/// Сколько последних строк вывода упавшей проверки попадает в итог.
const TAIL: usize = 40;

/// Чем кончилась одна проверка.
enum Ended {
    Passed,
    /// Прошла, но сама сказала, что проверить было нечем.
    Unverified(String),
    Failed(String),
}

/// Файл итога пишется по строке и сразу доходит до диска: зависшая машина не унесёт с собой, что шло последним.
struct Report(File);

impl Report {
    fn say(&mut self, line: &str) -> Result<()> {
        println!("{line}");
        writeln!(self.0, "{line}")?;
        self.0.sync_data().context("итог не дошёл до диска")
    }
}

#[derive(Default)]
struct Told {
    passed: usize,
    unverified: Vec<(String, String)>,
    trouble: Option<String>,
}

pub fn all(plan: &Plan, machine: &mut dyn Machine, report: &Path, limit: Duration) -> Result<()> {
    let file = File::create(report)
        .with_context(|| format!("не создался файл итога {}", report.display()))?;
    let mut report_file = Report(file);
    let total = plan.checks.len();
    report_file.say(&format!("Проверки на настоящей видеокарте: {total}"))?;
    let mut told = Told::default();
    let mut done = 0;
    for (number, check) in (1..).zip(&plan.checks) {
        report_file.say(&format!("[{number}/{total}] начата: {}", check.name))?;
        let logs = report.with_extension("log");
        let outcome = one(check, machine, &logs, limit);
        done = number;
        match outcome {
            Ok(Ended::Passed) => {
                told.passed += 1;
                report_file.say(&format!("[{number}/{total}] прошла"))?;
            }
            Ok(Ended::Unverified(why)) => {
                report_file.say(&format!("[{number}/{total}] НЕ ПРОВЕРЕНО: {why}"))?;
                told.unverified.push((check.name.clone(), why));
            }
            Ok(Ended::Failed(why)) => told.trouble = Some(format!("{}: {why}", check.name)),
            // Карта или журнал подвели: судить о проверке нельзя, идти дальше тоже.
            Err(error) => told.trouble = Some(format!("{}: {error:#}", check.name)),
        }
        if told.trouble.is_some() {
            break;
        }
    }
    tell(&mut report_file, plan, &told, done)?;
    report_file.say(&format!("Итог лежит в {}", report.display()))?;
    if let Some(trouble) = told.trouble {
        bail!("прогон остановлен: {trouble}");
    }
    Ok(())
}

fn tell(report: &mut Report, plan: &Plan, told: &Told, done: usize) -> Result<()> {
    report.say("")?;
    report.say(&format!("Прошли: {}", told.passed))?;
    report.say(&format!("Не проверено: {}", told.unverified.len()))?;
    for (name, why) in &told.unverified {
        report.say(&format!("  {name} — {why}"))?;
    }
    if let Some(trouble) = &told.trouble {
        report.say(&format!("БЕДА, прогон остановлен: {trouble}"))?;
        report.say(&format!("Не дошли: {}", plan.checks.len() - done))?;
        for check in &plan.checks[done..] {
            report.say(&format!("  {}", check.name))?;
        }
    }
    report.say(&format!(
        "Не запускаются этой командой: {}",
        plan.skipped.len()
    ))?;
    for (name, why) in &plan.skipped {
        report.say(&format!("  {name} — {why}"))?;
    }
    Ok(())
}

fn one(check: &Check, machine: &mut dyn Machine, logs: &Path, limit: Duration) -> Result<Ended> {
    machine.wait_until_free()?;
    let mark = machine.mark()?;
    let ended = process(check, logs, limit)?;
    let complaints = machine.complaints_since(&mark)?;
    if !complaints.is_empty() {
        // Ядро пожаловалось — это беда, даже если сама проверка довольна.
        let mut why = format!("ядро пожаловалось на карту:\n{}", complaints.join("\n"));
        if let Ended::Failed(own) = &ended {
            why = format!("{why}\nи сама проверка не прошла: {own}");
        }
        return Ok(Ended::Failed(why));
    }
    Ok(ended)
}

fn process(check: &Check, logs: &Path, limit: Duration) -> Result<Ended> {
    // Вывод идёт в файл: полный канал не остановит проверку, а при зависании он уже на диске.
    let output = File::create(logs).with_context(|| format!("не создался {}", logs.display()))?;
    let mut command = Command::new(&check.executable);
    command
        .current_dir(&check.folder)
        .env("CARGO_MANIFEST_DIR", &check.folder)
        .args(["--exact", &check.test, "--test-threads", "1"])
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output);
    if check.is_ignored {
        command.arg("--ignored");
    }
    // Своя группа: по сроку гасят проверку вместе с помощниками, которых она завела.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .with_context(|| format!("не запустился {}", check.executable.display()))?;
    let until = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if Instant::now() >= until {
            stop(&mut child)?;
            break None;
        }
        thread::sleep(GLANCE);
    };
    let printed = String::from_utf8_lossy(&fs::read(logs)?).into_owned();
    let Some(status) = status else {
        let why = format!("не кончилась за {} с и остановлена", limit.as_secs());
        return Ok(Ended::Failed(format!("{why}\n{}", tail(&printed))));
    };
    // Ноль пройденных — тоже успех для libtest: тест обязан найтись и пройти.
    if !(status.success() && printed.contains(" 1 passed")) {
        return Ok(Ended::Failed(format!("{status}\n{}", tail(&printed))));
    }
    let unverified = printed
        .lines()
        .find_map(|line| line.split_once(UNVERIFIED_MARK).map(|(_, why)| why));
    Ok(match unverified {
        Some(why) => Ended::Unverified(why.to_owned()),
        None => Ended::Passed,
    })
}

/// Гасит всю группу процессов проверки.
fn stop(child: &mut std::process::Child) -> Result<()> {
    if cfg!(unix) {
        let group = format!("-{}", child.id());
        let killed = Command::new("kill")
            .args(["-KILL", "--", &group])
            .status()?;
        if !killed.success() {
            bail!("не остановилась группа процессов {group}");
        }
    } else {
        child.kill()?;
    }
    child.wait()?;
    Ok(())
}

fn tail(printed: &str) -> String {
    let lines: Vec<&str> = printed.lines().collect();
    lines[lines.len().saturating_sub(TAIL)..].join("\n")
}

#[cfg(all(test, unix))]
#[path = "tests.rs"]
mod tests;
