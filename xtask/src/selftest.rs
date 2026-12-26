//! Проверка проверок: в копию репозитория вносится поломка, и правила архитектуры обязаны её назвать.
//! Копия без поломок обязана быть зелёной, иначе красное ничего не доказывает.

use crate::{
    architecture::{self, Lockfile},
    tree::git,
};
use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Что копируется: код и списки. Документация и эталоны правилам не нужны.
const COPIED_FOLDERS: &[&str] = &["src", "crates", "tests", "xtask", "examples"];
const EXCEPTIONS: &str = architecture::ratchet::EXCEPTIONS;
const IGNORED: &str = architecture::ignored::LIST;

enum Change {
    Append(&'static str, &'static str),
    /// Вставить строку после первой строки, равной заданной.
    After(&'static str, &'static str, &'static str),
    /// Удалить первую строку списка, которая не комментарий.
    DropEntry(&'static str),
}

struct Case {
    title: &'static str,
    changes: &'static [Change],
    /// Что обязано прозвучать; `None` — проверка обязана остаться зелёной.
    expected: Option<&'static str>,
}

const CASES: &[Case] = &[
    Case {
        title: "копия без поломок",
        changes: &[],
        expected: None,
    },
    Case {
        title: "обход в комментарии и в тестовом коде не считается",
        changes: &[Change::Append(
            "src/model/ids.rs",
            "\n// self.controller.apply(command); use egui::Vec2;\n#[cfg(test)]\nfn probe() { use crate::app::EditorApp; }\n",
        )],
        expected: None,
    },
    Case {
        title: "новая запрещённая зависимость крейта",
        changes: &[Change::After(
            "crates/property/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: Some("новое нарушение: crate | property | egui"),
    },
    Case {
        title: "крейт без правил зависимостей",
        // Крейт по пути внутри репозитория сам становится членом workspace.
        changes: &[
            Change::Append(
                "crates/unlisted/Cargo.toml",
                "[package]\nname = \"unlisted\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
            ),
            Change::Append("crates/unlisted/src/lib.rs", "\n"),
            Change::Append(
                "crates/property/Cargo.toml",
                "\n[dev-dependencies]\nunlisted = { path = \"../unlisted\" }\n",
            ),
        ],
        expected: Some("у крейта `unlisted` нет правил"),
    },
    Case {
        title: "новый обход контроллера",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(app: &mut EditorApp) { app.controller.apply(command); }\n",
        )],
        expected: Some("новое нарушение: bypass | src/app/preview.rs | controller.apply"),
    },
    Case {
        title: "модель называет приложение",
        changes: &[Change::Append(
            "src/model/ids.rs",
            "\nfn probe() -> Option<crate::app::EditorApp> { None }\n",
        )],
        expected: Some("новое нарушение: direction | src/model/ids.rs | app"),
    },
    Case {
        title: "окно в документе",
        changes: &[Change::Append("src/model/ids.rs", "\nuse egui::Vec2;\n")],
        expected: Some("новое нарушение: extern | src/model/ids.rs | egui"),
    },
    Case {
        title: "лишний выключенный тест",
        changes: &[Change::Append(
            "src/model/ids.rs",
            "\n#[cfg(test)]\nmod probe {\n    #[test]\n    #[ignore = \"проверка проверок\"]\n    fn switched_off() {}\n}\n",
        )],
        expected: Some("новый выключенный тест: src/model/ids.rs::probe::switched_off"),
    },
    Case {
        title: "удалённая строка списка исключений",
        changes: &[Change::DropEntry(EXCEPTIONS)],
        expected: Some("новое нарушение"),
    },
    Case {
        title: "удалённая строка списка выключенных тестов",
        changes: &[Change::DropEntry(IGNORED)],
        expected: Some("новый выключенный тест"),
    },
    Case {
        title: "строка списка, которой нечему соответствовать",
        changes: &[Change::Append(
            EXCEPTIONS,
            "\nbypass | src/app/nowhere.rs | controller.apply | 1 | CORE-04 | проверка проверок\n",
        )],
        expected: Some("список устарел"),
    },
];

pub fn run(root: &Path) -> Result<()> {
    let copy = std::env::temp_dir().join(format!("fasticut-selftest-{}", std::process::id()));
    let outcome = copy_repository(root, &copy).and_then(|()| try_cases(&copy));
    // Копия нужна только на время прогона, удаляется и после провала.
    fs::remove_dir_all(&copy).with_context(|| format!("не удалилась {}", copy.display()))?;
    outcome
}

fn copy_repository(root: &Path, copy: &Path) -> Result<()> {
    let listed = git(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    let listed = String::from_utf8(listed)?;
    for path in listed.split('\0').filter(|path| !path.is_empty()) {
        let is_wanted = path
            .split_once('/')
            .is_none_or(|(folder, _)| COPIED_FOLDERS.contains(&folder));
        let source = root.join(path);
        // Удалённый, но ещё не закоммиченный файл git называет, а на диске его нет.
        if !is_wanted || !source.is_file() {
            continue;
        }
        let target = copy.join(path);
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::copy(&source, &target).with_context(|| format!("не копируется {path}"))?;
    }
    Ok(())
}

fn try_cases(copy: &Path) -> Result<()> {
    let mut failed = 0;
    for case in CASES {
        let originals = apply(copy, case.changes)?;
        let report = architecture::check(copy, Lockfile::MayChange);
        restore(originals)?;
        let report = report.with_context(|| format!("поломка «{}»", case.title))?;
        let said: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
        let is_right = match case.expected {
            Some(expected) => said.iter().any(|problem| problem.contains(expected)),
            None => said.is_empty(),
        };
        if is_right {
            println!("поймано как надо: {}", case.title);
        } else {
            failed += 1;
            println!("НЕ ПОЙМАНО: {}\n{}", case.title, said.join("\n"));
        }
    }
    if failed > 0 {
        bail!("проверки пропустили поломок: {failed}");
    }
    Ok(())
}

/// Что вернуть на место: путь и прежнее содержимое, `None` — файла не было.
type Originals = Vec<(PathBuf, Option<String>)>;

fn apply(copy: &Path, changes: &[Change]) -> Result<Originals> {
    let mut originals = Vec::new();
    for change in changes {
        let file = match change {
            Change::Append(file, _) | Change::After(file, _, _) | Change::DropEntry(file) => *file,
        };
        let path = copy.join(file);
        let before = path
            .is_file()
            .then(|| fs::read_to_string(&path))
            .transpose()?;
        let text = before.clone().unwrap_or_default();
        let after = match change {
            Change::Append(_, added) => format!("{text}{added}"),
            Change::After(_, line, added) => {
                let marker = format!("{line}\n");
                if !text.contains(&marker) {
                    bail!("в {file} нет строки {line}: поломка не вносится");
                }
                text.replacen(&marker, &format!("{marker}{added}\n"), 1)
            }
            Change::DropEntry(_) => {
                let entry = text
                    .lines()
                    .find(|line| !line.trim().is_empty() && !line.starts_with('#'))
                    .with_context(|| format!("список {file} пуст: удалять нечего"))?;
                text.replacen(&format!("{entry}\n"), "", 1)
            }
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(&path, after)?;
        originals.push((path, before));
    }
    Ok(originals)
}

fn restore(originals: Originals) -> Result<()> {
    // В обратном порядке: один файл мог меняться дважды.
    for (path, before) in originals.into_iter().rev() {
        match before {
            Some(text) => fs::write(&path, text)?,
            None => fs::remove_file(&path)?,
        }
    }
    Ok(())
}
