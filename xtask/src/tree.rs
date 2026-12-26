//! Состояние репозитория до и после тестов. Незакоммиченная работа не мешает: сравнивается «было — стало».

use anyhow::{Context, Result, bail};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

/// Эталонные картинки. Кандидаты и разницы рядом с ними git не показывает, поэтому смотрим папку.
const GOLDENS: &str = "docs/visual-parity/goldens";
const REJECTED: &[&str] = &[".new.png", ".diff.png"];

pub struct Snapshot {
    status: BTreeSet<String>,
    /// Ловит правку файла, который уже был изменён до тестов.
    changes: Vec<u8>,
    rejected: BTreeSet<String>,
}

impl Snapshot {
    pub fn take(root: &Path) -> Result<Self> {
        let status = git(root, &["status", "--porcelain", "--untracked-files=all"])?;
        let status = String::from_utf8_lossy(&status)
            .lines()
            .map(str::to_owned)
            .collect();
        let changes = git(root, &["diff", "HEAD", "--binary"])?;
        let mut rejected = BTreeSet::new();
        let goldens = root.join(GOLDENS);
        if goldens.is_dir() {
            for entry in fs::read_dir(goldens)? {
                let name = entry?.file_name().to_string_lossy().into_owned();
                if REJECTED.iter().any(|end| name.ends_with(end)) {
                    rejected.insert(name);
                }
            }
        }
        Ok(Self {
            status,
            changes,
            rejected,
        })
    }

    pub fn same_as(&self, before: &Self) -> Result<()> {
        let mut complaints: Vec<String> = self
            .status
            .symmetric_difference(&before.status)
            .cloned()
            .collect();
        complaints.extend(
            self.rejected
                .difference(&before.rejected)
                .map(|name| format!("расхождение с эталоном: {GOLDENS}/{name}")),
        );
        if complaints.is_empty() && self.changes != before.changes {
            complaints.push("изменилось содержимое уже изменённого файла".to_owned());
        }
        if !complaints.is_empty() {
            bail!("тесты изменили репозиторий:\n{}", complaints.join("\n"));
        }
        println!("репозиторий не изменился");
        Ok(())
    }
}

pub fn git(root: &Path, arguments: &[&str]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .current_dir(root)
        .args(arguments)
        .output()
        .context("не запустился git")?;
    if !output.status.success() {
        bail!(
            "git {}: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}
