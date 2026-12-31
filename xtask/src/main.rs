//! `cargo xtask` — задачи репозитория Fasticreator, см. `docs/core/checks.md`.

mod check;
mod language;
mod mutants;
mod selftest;
mod suites;
mod tree;
mod unverified;

#[path = "../../tests/architecture/mod.rs"]
mod architecture;

use anyhow::{Context, Result, bail};
use check::{Profile, Request};
use language::Purpose;
use std::{num::NonZeroUsize, path::PathBuf, process::ExitCode};

const USAGE: &str = "\
cargo xtask check                                 всё, на этой машине с этой видеокартой
cargo xtask check --fast                          формат и правила архитектуры, без сборки приложения
cargo xtask check --profile ci-linux              всё на программной видеокарте (CI)
cargo xtask check --profile portable              переносимые крейты этой системы
cargo xtask check --profile mobile --target T     переносимые крейты под Android или iOS
cargo xtask selftest                              намеренные поломки обязаны дать красное
cargo xtask language                              описания языка и сообщений совпадают с программой
cargo xtask language --write                      записать эти описания заново

  --jobs N        сколько тестовых процессов идут одновременно (по умолчанию 2)
  --app-parts N   на сколько процессов делить тесты приложения и движка (по умолчанию 4)

Тесты с #[ignore] не запускаются никогда: часть из них вешает видеоблок.
Без сети всё работает, когда крейты скачаны; cargo запретить в сеть: CARGO_NET_OFFLINE=true.
";

/// Два процесса и четыре части приложения: видеопамяти ноутбука хватает, а ядра не простаивают.
const DEFAULT_JOBS: NonZeroUsize = NonZeroUsize::new(2).unwrap();
const DEFAULT_APP_PARTS: NonZeroUsize = NonZeroUsize::new(4).unwrap();

enum Task {
    Check(Request),
    Selftest,
    Language(Purpose),
    Help,
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match parse(&arguments).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: Task) -> Result<()> {
    // Крейт лежит в корне репозитория: папка над ним и есть корень.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = root.parent().context("у крейта xtask нет папки выше")?;
    match task {
        Task::Check(request) => check::run(root, &request),
        Task::Selftest => selftest::run(root),
        Task::Language(purpose) => language::run(root, purpose),
        Task::Help => {
            print!("{USAGE}");
            Ok(())
        }
    }
}

fn parse(arguments: &[String]) -> Result<Task> {
    let mut arguments = arguments.iter().map(String::as_str);
    let task = arguments.next();
    match task {
        None | Some("help" | "--help") => return Ok(Task::Help),
        Some("selftest") => {
            if let Some(extra) = arguments.next() {
                bail!("у selftest нет ключей, лишнее: {extra}\n{USAGE}");
            }
            return Ok(Task::Selftest);
        }
        Some("language") => {
            let purpose = match (arguments.next(), arguments.next()) {
                (None, None) => Purpose::Compare,
                (Some("--write"), None) => Purpose::Write,
                (first, second) => {
                    let extra = [first, second].into_iter().flatten().collect::<Vec<_>>();
                    bail!(
                        "у language один ключ --write, а названо: {}\n{USAGE}",
                        extra.join(" ")
                    );
                }
            };
            return Ok(Task::Language(purpose));
        }
        Some("check") => {}
        Some(other) => bail!("неизвестная задача {other}\n{USAGE}"),
    }
    let mut profile = None;
    let mut target = None;
    let mut jobs = DEFAULT_JOBS;
    let mut app_parts = DEFAULT_APP_PARTS;
    while let Some(key) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .with_context(|| format!("у ключа {key} нет значения"))
        };
        let chosen = match key {
            "--fast" => Some("fast"),
            "--profile" => Some(value()?),
            "--target" => {
                target = Some(value()?.to_owned());
                None
            }
            "--jobs" => {
                jobs = value()?.parse().context("--jobs: целое больше нуля")?;
                None
            }
            "--app-parts" => {
                app_parts = value()?.parse().context("--app-parts: целое больше нуля")?;
                None
            }
            other => bail!("неизвестный ключ {other}\n{USAGE}"),
        };
        if let Some(name) = chosen
            && profile.replace(name).is_some()
        {
            bail!("профиль назван дважды");
        }
    }
    let profile = match (profile.unwrap_or("full"), target) {
        ("full", None) => Profile::Full,
        ("fast", None) => Profile::Fast,
        ("ci-linux", None) => Profile::CiLinux,
        ("portable", None) => Profile::Portable,
        ("mobile", Some(target)) => Profile::Mobile { target },
        ("mobile", None) => bail!("профилю mobile нужен --target"),
        (other, None) => bail!("неизвестный профиль {other}\n{USAGE}"),
        (other, Some(_)) => bail!("--target нужен только профилю mobile, а не {other}"),
    };
    Ok(Task::Check(Request {
        profile,
        jobs,
        app_parts,
    }))
}
