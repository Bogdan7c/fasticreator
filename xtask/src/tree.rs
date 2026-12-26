//! Состояние репозитория до и после тестов. Незакоммиченная работа не мешает: сравнивается «было — стало».

use anyhow::{Context, Result, bail};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

/// Эталонные картинки. Кандидаты и разницы рядом с ними git не показывает.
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
        if complaints.is_empty() && self.changes != before.changes {
            complaints.push("изменилось содержимое уже изменённого файла".to_owned());
        }
        if !complaints.is_empty() {
            bail!("тесты изменили репозиторий:\n{}", complaints.join("\n"));
        }
        println!("репозиторий не изменился");
        Ok(())
    }

    /// Картинки, которые оставили несошедшиеся с эталоном тесты. Это не ошибка дерева: такой тест уже
    /// упал и сам решает судьбу прогона, а картинки нужны человеку, чтобы увидеть разницу.
    pub fn new_rejected(&self, before: &Self) -> Vec<String> {
        self.rejected
            .difference(&before.rejected)
            .map(|name| format!("{GOLDENS}/{name}"))
            .collect()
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Репозиторий с одним закоммиченным файлом и тем же `.gitignore` для картинок, что у нас.
    fn repository(name: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("fasticreator-tree-{name}-{}", std::process::id()));
        fs::create_dir_all(root.join(GOLDENS)).unwrap();
        fs::write(
            root.join(".gitignore"),
            format!("/{GOLDENS}/*.new.png\n/{GOLDENS}/*.diff.png\n"),
        )
        .unwrap();
        fs::write(root.join("lib.rs"), "one").unwrap();
        fs::write(root.join(GOLDENS).join("window.png"), "accepted").unwrap();
        git(&root, &["init", "--quiet"]).unwrap();
        git(&root, &["add", "."]).unwrap();
        let author = ["-c", "user.name=check", "-c", "user.email=check@localhost"];
        let commit = ["commit", "--quiet", "--no-gpg-sign", "-m", "start"];
        git(&root, &[&author[..], &commit[..]].concat()).unwrap();
        root
    }

    fn verdict(name: &str, before: impl Fn(&Path), tests: impl Fn(&Path)) -> (bool, Vec<String>) {
        let root = repository(name);
        before(&root);
        let first = Snapshot::take(&root).unwrap();
        tests(&root);
        let after = Snapshot::take(&root).unwrap();
        let verdict = (after.same_as(&first).is_ok(), after.new_rejected(&first));
        // Объекты git только для чтения: на Windows это мешает удалению, но не проверке.
        let _ = fs::remove_dir_all(&root);
        verdict
    }

    fn write(root: &Path, file: &str, text: &str) {
        fs::write(root.join(file), text).unwrap();
    }

    #[test]
    fn a_test_that_touches_the_repository_is_caught() {
        let nothing = |_: &Path| {};
        let changed = |root: &Path| write(root, "lib.rs", "two");
        assert!(verdict("quiet", nothing, nothing).0);
        assert!(!verdict("changed", nothing, changed).0);
        assert!(!verdict("created", nothing, |root| write(root, "stray", "x")).0);
        let golden = format!("{GOLDENS}/window.png");
        assert!(!verdict("golden", nothing, |root| write(root, &golden, "updated")).0);
        // Незакоммиченная работа не мешает, но и её дальнейшая правка тестом видна.
        assert!(verdict("dirty", changed, nothing).0);
        assert!(!verdict("dirtier", changed, |root| write(root, "lib.rs", "three")).0);
    }

    #[test]
    fn rejected_pictures_are_named_but_do_not_fail_the_tree() {
        let candidate = format!("{GOLDENS}/window.new.png");
        let (is_clean, shown) = verdict("rejected", |_| {}, |root| write(root, &candidate, "x"));
        assert!(is_clean);
        assert_eq!(shown, [candidate.as_str()]);
    }
}
