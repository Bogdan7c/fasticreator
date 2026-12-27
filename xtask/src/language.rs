//! Описание языка правок и чтений лежит в репозитории, чтобы перемена языка была видна в разнице. Собирает его сам
//! крейт `operations` из типов, которыми разбирает присланное, поэтому разойтись с программой файл не может — только
//! отстать.

use crate::check::cargo_program;
use anyhow::{Context, Result, bail};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

const FILE: &str = "docs/core/language.json";
/// Больше строк разницы в выводе не помогает: целиком её покажет git после записи.
const SHOWN_LINES: usize = 80;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    /// Отставший файл — ошибка.
    Compare,
    Write,
}

pub fn run(root: &Path, purpose: Purpose) -> Result<()> {
    println!("\n==> язык правок: {FILE}");
    let assembled = assembled(root)?;
    let path = root.join(FILE);
    match purpose {
        Purpose::Write => {
            fs::write(&path, &assembled).with_context(|| format!("не записался {FILE}"))?;
            println!("записан");
            Ok(())
        }
        Purpose::Compare => {
            let known = fs::read(&path).with_context(|| format!("не прочитался {FILE}"))?;
            if known == assembled {
                println!("описание совпадает с программой");
                return Ok(());
            }
            show_difference(root, &assembled)?;
            bail!("язык изменился, а {FILE} — нет: cargo xtask language --write");
        }
    }
}

fn assembled(root: &Path) -> Result<Vec<u8>> {
    let done = Command::new(cargo_program())
        .current_dir(root)
        .args(["run", "--quiet", "--locked"])
        .args(["--package", "operations", "--example", "language"])
        .stderr(Stdio::inherit())
        .output()
        .context("не запустилась сборка описания языка")?;
    if !done.status.success() {
        bail!("описание языка не собралось: {}", done.status);
    }
    Ok(done.stdout)
}

fn show_difference(root: &Path, assembled: &[u8]) -> Result<()> {
    let mut git = Command::new("git")
        .current_dir(root)
        .args(["diff", "--no-index", "--unified=1", "--", FILE, "-"])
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
        bail!("git diff не принял описание языка");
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
