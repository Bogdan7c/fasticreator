//! Проверка проверок: в копию репозитория вносится поломка, и правила архитектуры обязаны её назвать.
//! Копия без поломок обязана быть зелёной, иначе красное ничего не доказывает. Запускатель тестов и
//! чистоту дерева проверяют тесты самого `xtask`: они идут следом.

use crate::{
    architecture::{self, Lockfile},
    check::cargo,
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
    /// Ещё раз повторить обход, уже записанный первым в списке исключений.
    RepeatListedBypass,
}

struct Case {
    title: &'static str,
    changes: &'static [Change],
    /// Что обязано прозвучать; пусто — проверка обязана остаться зелёной.
    expected: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        title: "копия без поломок",
        changes: &[],
        expected: &[],
    },
    Case {
        title: "обход в комментарии и в тестовом коде не считается",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n// self.controller.apply(command); use egui::Vec2;\n#[cfg(test)]\nfn probe() { use crate::app::EditorApp; }\n",
        )],
        expected: &[],
    },
    Case {
        title: "новая запрещённая зависимость крейта",
        changes: &[Change::After(
            "crates/property/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | property | egui"],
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
        expected: &["у крейта `unlisted` нет правил"],
    },
    Case {
        title: "окно завело себе второй документ",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(own: &mut crate::editor::EditorController) { own.undo(); }\n",
        )],
        expected: &["новое нарушение: bypass | src/app/preview.rs | EditorController"],
    },
    Case {
        title: "обходы через методы записи",
        changes: &[Change::Append(
            "src/app/preview.rs",
            "\nfn probe(app: &mut EditorApp) {\n    app.settings.change_as_owner(patch);\n    \
             app.state.curves.save(curve);\n    app.state.title_styles.forget(name);\n}\n",
        )],
        expected: &[
            "bypass | src/app/preview.rs | change_as_owner",
            "bypass | src/app/preview.rs | curves.save",
            "bypass | src/app/preview.rs | title_styles.forget",
        ],
    },
    Case {
        title: "новый метод записи у полки сразу под охраной",
        changes: &[
            Change::After(
                "src/curve_shelf.rs",
                "impl CurveShelf {",
                "    pub fn selftest_write<F: Fn(u8) -> u8>(&mut self, _: F) {}",
            ),
            Change::Append(
                "src/app/preview.rs",
                "\nfn probe(app: &mut EditorApp) { app.state.curves.selftest_write(same); }\n",
            ),
        ],
        expected: &["bypass | src/app/preview.rs | curves.selftest_write"],
    },
    Case {
        title: "рабочий код после тестового `const fn`",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\nstruct Probe;\nimpl Probe {\n    #[cfg(test)]\n    const fn absent() {}\n    \
             fn follow(app: &mut App) { app.settings.change_as_owner(patch); }\n}\n",
        )],
        expected: &["bypass | crates/document/src/model/ids.rs | change_as_owner"],
    },
    Case {
        title: "корень программы звёздочкой",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse super::*;\nfn probe(_: app::EditorApp) {}\n",
        )],
        expected: &["новое нарушение: direction | src/personal_home.rs | crate"],
    },
    Case {
        title: "записанный обход стал повторяться",
        changes: &[Change::RepeatListedBypass],
        expected: &["стало 2 вместо 1"],
    },
    Case {
        title: "нижний модуль называет приложение",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nfn probe() -> Option<crate::app::EditorApp> { None }\n",
        )],
        expected: &["новое нарушение: direction | src/personal_home.rs | app"],
    },
    Case {
        title: "модель называет команды",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\nfn probe() -> Option<crate::editor::EditorCommand> { None }\n",
        )],
        expected: &["новое нарушение: direction | crates/document/src/model/ids.rs | editor"],
    },
    Case {
        title: "средства тестов документа рабочим кодом не считаются",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n#[cfg(any(test, feature = \"test-support\"))]\nfn probe() -> Option<crate::editor::EditorCommand> { None }\n",
        )],
        expected: &[],
    },
    Case {
        title: "окно в документе",
        changes: &[Change::After(
            "crates/document/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | document | egui"],
    },
    Case {
        title: "движок в документе",
        changes: &[Change::After(
            "crates/document/Cargo.toml",
            "[dependencies]",
            "physics = { path = \"../physics\" }",
        )],
        expected: &["новое нарушение: crate | document | physics"],
    },
    Case {
        title: "окно в движке",
        changes: &[Change::After(
            "crates/engine/Cargo.toml",
            "[dependencies]",
            "egui.workspace = true",
        )],
        expected: &["новое нарушение: crate | engine | egui"],
    },
    Case {
        title: "нижний модуль движка называет верхний и правит настройки окна",
        changes: &[Change::Append(
            "crates/engine/src/cache_folder.rs",
            "\nfn probe(app: &mut App) -> Option<crate::export::ExportJobId> { app.settings.change_as_owner(patch); None }\n",
        )],
        expected: &[
            "новое нарушение: direction | crates/engine/src/cache_folder.rs | export",
            "bypass | crates/engine/src/cache_folder.rs | change_as_owner",
        ],
    },
    Case {
        title: "нижний модуль программы называет движок",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse crate::{engine::plan::PlaybackPlan, media::MediaPath};\n",
        )],
        expected: &[
            "новое нарушение: direction | src/personal_home.rs | engine",
            "новое нарушение: direction | src/personal_home.rs | media",
        ],
    },
    Case {
        title: "окно в модуле будущего ядра",
        changes: &[Change::Append(
            "src/personal_home.rs",
            "\nuse egui::Vec2;\n",
        )],
        expected: &["новое нарушение: extern | src/personal_home.rs | egui"],
    },
    Case {
        title: "лишний выключенный тест",
        changes: &[Change::Append(
            "crates/document/src/model/ids.rs",
            "\n#[cfg(test)]\nmod probe {\n    #[test]\n    #[ignore = \"проверка проверок\"]\n    fn switched_off() {}\n}\n",
        )],
        expected: &[
            "новый выключенный тест: crates/document/src/model/ids.rs::probe::switched_off",
        ],
    },
    Case {
        title: "новая служба в окне: свой поток, опрос по таймеру и свой исполнитель",
        changes: &[
            Change::Append(
                "src/app/preview.rs",
                "\nfn probe() { std::thread::Builder::new(); }\n\
                 fn asks(app: &EditorApp, context: &egui::Context) {\n    \
                 context.request_repaint_after(app.config.background.tracking_interval);\n}\n",
            ),
            Change::Append(
                "src/app/services.rs",
                "\nstruct Probe { counting: Box<dyn BeatCounting> }\n",
            ),
        ],
        expected: &[
            "новое нарушение: service | src/app/preview.rs | thread",
            "новое нарушение: service | src/app/preview.rs | background.tracking_interval",
            "новое нарушение: service | src/app/services.rs | dyn BeatCounting",
        ],
    },
    Case {
        title: "служба на своём месте и потоки самого окна — не нарушение",
        changes: &[
            Change::Append(
                "src/session/works/tools.rs",
                "\nfn probe() { std::thread::Builder::new(); }\n",
            ),
            Change::Append(
                "src/app/file_dialogs.rs",
                "\nfn probe() { std::thread::Builder::new(); }\n",
            ),
            Change::Append(
                "src/app/preview.rs",
                "\n#[cfg(test)]\nfn probe() { std::thread::spawn(|| ()); }\n",
            ),
        ],
        expected: &[],
    },
    Case {
        title: "удалённая строка списка исключений",
        changes: &[Change::DropEntry(EXCEPTIONS)],
        expected: &["новое нарушение"],
    },
    Case {
        title: "удалённая строка списка выключенных тестов",
        changes: &[Change::DropEntry(IGNORED)],
        expected: &["новый выключенный тест"],
    },
    Case {
        title: "строка списка, которой нечему соответствовать",
        changes: &[Change::Append(
            EXCEPTIONS,
            "\nbypass | src/app/nowhere.rs | controller.apply | 1 | CORE-04 | проверка проверок\n",
        )],
        expected: &["список устарел"],
    },
];

pub fn run(root: &Path) -> Result<()> {
    let copy = std::env::temp_dir().join(format!("fasticreator-selftest-{}", std::process::id()));
    let outcome = copy_repository(root, &copy).and_then(|()| try_cases(&copy));
    // Копия нужна только на время прогона, удаляется и после провала.
    fs::remove_dir_all(&copy).with_context(|| format!("не удалилась {}", copy.display()))?;
    let runner = cargo(root, ["test", "--locked"], &["-p", "xtask"]);
    outcome.and(runner)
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
        let is_said = |expected: &&str| said.iter().any(|problem| problem.contains(expected));
        let is_right = if case.expected.is_empty() {
            said.is_empty()
        } else {
            case.expected.iter().all(is_said)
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
        let (file, call) = match change {
            Change::Append(file, _) | Change::After(file, _, _) | Change::DropEntry(file) => {
                ((*file).to_owned(), String::new())
            }
            Change::RepeatListedBypass => listed_bypass(copy)?,
        };
        let path = copy.join(&file);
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
            Change::RepeatListedBypass => {
                format!("{text}\nfn again(app: &mut EditorApp) {{ app.{call}(); }}\n")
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

/// Файл и вызов первого обхода из списка, записанного один раз.
fn listed_bypass(copy: &Path) -> Result<(String, String)> {
    let text = fs::read_to_string(copy.join(EXCEPTIONS))?;
    text.lines()
        .find_map(|line| {
            let fields: Vec<&str> = line.split('|').map(str::trim).collect();
            match fields.as_slice() {
                ["bypass", file, call, "1", ..] if call.contains('.') => {
                    Some(((*file).to_owned(), (*call).to_owned()))
                }
                _ => None,
            }
        })
        .context("в списке исключений нет однократного обхода: повторять нечего")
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
