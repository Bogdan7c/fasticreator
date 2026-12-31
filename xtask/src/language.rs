//! Описания языка, сообщений и программы лежат в репозитории, чтобы их перемена была видна в разнице. Собирают их сами
//! крейты из типов, которыми разбирают присланное, поэтому разойтись с программой файл не может — только отстать.
//!
//! Язык и сообщения печатают примеры переносимых крейтов. То, что умеет программа сверх них, — действия, чтения, ресурсы —
//! печатает она сама, а собирается она только под Linux: на других системах это описание названо непроверенным.

use crate::check::cargo_program;
use anyhow::{Context, Result, bail};
use std::{
    ffi::OsStr,
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// Кто печатает описание.
enum Printer {
    /// Пример переносимого крейта.
    Example {
        package: &'static str,
        example: &'static str,
    },
    /// Сама программа по своему служебному ключу.
    Program {
        package: &'static str,
        flag: &'static str,
    },
}

impl Printer {
    /// Ключи `cargo run`, которыми его зовут.
    fn arguments(&self) -> Vec<&'static str> {
        match *self {
            Self::Example { package, example } => {
                vec!["--package", package, "--example", example]
            }
            Self::Program { package, flag } => vec!["--package", package, "--", flag],
        }
    }
}

/// Файл и тот, кто его печатает.
pub struct Described {
    what: &'static str,
    pub file: &'static str,
    printer: Printer,
}

impl Described {
    /// Собирается ли печатающий на этой системе.
    pub fn is_built_here(&self) -> bool {
        match self.printer {
            Printer::Example { .. } => true,
            Printer::Program { .. } => cfg!(target_os = "linux"),
        }
    }
}

pub const ALL: [Described; 3] = [
    Described {
        what: "язык правок",
        file: "docs/core/language.json",
        printer: Printer::Example {
            package: "operations",
            example: "language",
        },
    },
    Described {
        what: "сообщения ядра",
        file: "docs/core/protocol.json",
        printer: Printer::Example {
            package: "kernel",
            example: "protocol",
        },
    },
    Described {
        what: "действия и чтения программы",
        file: "docs/core/program.json",
        printer: Printer::Program {
            package: "fasticreator",
            flag: "--describe-program",
        },
    },
];
/// Больше строк разницы в выводе не помогает: целиком её покажет git после записи.
const SHOWN_LINES: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Отставший файл — ошибка.
    Compare,
    Write,
}

pub fn run(root: &Path, purpose: Purpose) -> Result<()> {
    ALL.iter()
        .try_for_each(|described| run_one(root, described, purpose))
}

fn run_one(root: &Path, described: &Described, purpose: Purpose) -> Result<()> {
    let Described { what, file, .. } = described;
    println!("\n==> {what}: {file}");
    if !described.is_built_here() {
        println!("НЕ ПРОВЕРЕНО: {file} печатает приложение, а оно собирается только под Linux");
        return Ok(());
    }
    let assembled = assembled(root, described, &[])?;
    let path = root.join(file);
    match purpose {
        Purpose::Write => {
            fs::write(&path, &assembled).with_context(|| format!("не записался {file}"))?;
            println!("записан");
            Ok(())
        }
        Purpose::Compare => {
            let known = fs::read(&path).with_context(|| format!("не прочитался {file}"))?;
            if known == assembled {
                println!("описание совпадает с программой");
                return Ok(());
            }
            show_difference(root, file, &assembled)?;
            bail!("{what}: программа изменилась, а {file} — нет: cargo xtask language --write");
        }
    }
}

/// Описание, как его собирает программа из `root`. `environment` — добавки к окружению сборки.
pub fn assembled(
    root: &Path,
    described: &Described,
    environment: &[(&str, &OsStr)],
) -> Result<Vec<u8>> {
    let Described { file, printer, .. } = described;
    let done = Command::new(cargo_program())
        .current_dir(root)
        .envs(environment.iter().copied())
        .args(["run", "--quiet", "--locked"])
        .args(printer.arguments())
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("не запустилась сборка описания {file}"))?;
    if !done.status.success() {
        bail!("описание {file} не собралось: {}", done.status);
    }
    Ok(done.stdout)
}

fn show_difference(root: &Path, file: &str, assembled: &[u8]) -> Result<()> {
    let mut git = Command::new("git")
        .current_dir(root)
        .args(["diff", "--no-index", "--unified=1", "--", file, "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("не запустился git diff")?;
    let mut input = git.stdin.take().context("git diff не читает ввод")?;
    let text = assembled.to_vec();
    // Пишем со стороны: git начинает отвечать, не дочитав, и встречные каналы заперли бы друг друга.
    let writer = std::thread::spawn(move || input.write_all(&text));
    let shown = git.wait_with_output().context("git diff не ответил")?;
    let written = writer.join();
    if !matches!(written, Ok(Ok(()))) {
        bail!("git diff не принял описание");
    }
    let difference = String::from_utf8_lossy(&shown.stdout);
    for line in difference.lines().take(SHOWN_LINES) {
        println!("{line}");
    }
    let rest = difference.lines().count().saturating_sub(SHOWN_LINES);
    if rest > 0 {
        println!("… и ещё строк: {rest}");
    }
    Ok(())
}
