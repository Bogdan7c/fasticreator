//! `cargo xtask check --card` — проверки, которым нужна настоящая видеокарта и её кодер. Обычный прогон их не запускает:
//! часть выключена `#[ignore]`, потому что кодировать можно только в свежем процессе и по одному.
//!
//! Правила прогона:
//! - каждая проверка — отдельный процесс, по очереди, никогда две разом (и два таких прогона тоже);
//! - перед каждой карта должна быть свободна, после каждой читается журнал ядра;
//! - первая беда (упала, зависла, карта занята, ядро пожаловалось) останавливает прогон;
//! - итог печатается и по ходу дела пишется в файл: если машина повиснет, в нём видно, на чём.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `plan` | Какие проверки запускать: из `tests/ignored.txt` и `ci-unverified.txt` |
//! | `machine` | Свободна ли карта и что сказало ядро |
//! | `run` | Сам прогон и итог |

mod machine;
pub mod plan;
mod run;

use crate::{mutants::target_directory, suites, unverified};
use anyhow::{Context, Result, bail};
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Что делать с составленным списком.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Run,
    /// Только показать, что и в каком порядке запустится: карту это не занимает.
    Show,
}

/// Дольше этого одна проверка не идёт: зависший кодер не должен держать прогон всю ночь. Самые долгие проверки с настоящим
/// кодером укладываются в несколько минут; ключом запуска срок меняют.
pub const USUAL_LIMIT: Duration = Duration::from_secs(900);

/// Выключенные проверки, которые эта команда запускает, узнаются по началу причины. Остальные — замеры, картинки для глаз,
/// нужные модели и ролики — названы в итоге как не запускавшиеся. Проверок экспорта внутри `media-engine` тут нет намеренно:
/// они кодируют в процессе, который уже закрывал декодеры, и вешают видеоблок.
const CARD_REASONS: [&str; 3] = [
    "нужен кодер видеокарты",
    "кодирует на видеокарте",
    "рисует кадры в поверхности видеоблока",
];

pub fn run(root: &Path, purpose: Purpose, limit: Duration) -> Result<()> {
    if !cfg!(target_os = "linux") {
        bail!("проверки видеокарты идут только под Linux: им нужны VAAPI и журнал ядра");
    }
    let ignored = fs::read_to_string(root.join(plan::IGNORED_LIST))
        .with_context(|| format!("не читается {}", plan::IGNORED_LIST))?;
    let unverified = fs::read_to_string(root.join(unverified::LIST))
        .with_context(|| format!("не читается {}", unverified::LIST))?;
    let binaries = plan::binaries(&suites::build(root)?)?;
    let lists = plan::Lists {
        ignored: &ignored,
        unverified: &unverified,
    };
    let plan = plan::make(root, &binaries, &lists, &CARD_REASONS)?;
    if purpose == Purpose::Show {
        print!("{}", plan.shown());
        return Ok(());
    }
    // Замок общий для всей машины: кодирование из двух копий репозитория разом тоже недопустимо.
    let _alone = machine::lock(&std::env::temp_dir().join("fasticreator-card.lock"))?;
    let since = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let folder = target_directory(root)?.join("card");
    fs::create_dir_all(&folder).with_context(|| format!("не создалась {}", folder.display()))?;
    let report = folder.join(format!("report-{since}.txt"));
    let mut card = machine::Radeon::found()?;
    run::all(&plan, &mut card, &report, limit)
}
