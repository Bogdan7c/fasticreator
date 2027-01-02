//! Исполняемые правила архитектуры (`docs/core/contracts.md`, разделы 1 и 11).
//!
//! Один код для двух запусков: `tests/architecture.rs` внутри `cargo test` и `cargo xtask check`, которому
//! не нужно собирать приложение. Модуль читает репозиторий по переданному корню, поэтому
//! `cargo xtask selftest` может проверить им копию с намеренной поломкой.
//!
//! Правила:
//! - `direction` — модули `src`, крейтов `engine` и `document` зависят только «вниз» по порядку из [`layers`];
//! - `extern` — будущие крейты ядра не называют окно, видеокарту и движок;
//! - `bypass` — никто не меняет документ, настройки и полки мимо владельца ([`bypass`]);
//! - `service` — в окне не заводят новых служб ([`services`]);
//! - `crate` — направление зависимостей крейтов по `cargo metadata` ([`crates`]);
//! - `window` — у каждого состояния окна из инвентаря есть просьба чужой программы или причина, почему её нет ([`window`]);
//! - `frame` — каждый шаг кадра окна назван в `docs/core/pump.md` вместе с причиной ([`frame`]);
//! - `channel` — конец канала не сходит за тишину ([`channels`]);
//! - `irreversible` — каждое место, где файл заменяют или удаляют, названо вместе с проверкой, которая его стережёт ([`irreversible`]);
//! - `homes` — программа, которую проверка запускает отдельно, живёт в папках проверки ([`homes`]);
//! - `disk` — к файлу проекта, копиям и запискам о них ходят через одну дверь ([`disk`]);
//! - `ignored` — список выключенных тестов совпадает с `tests/ignored.txt` ([`ignored`]);
//! - `leftover` — в коде не осталось временных строк отладки ([`leftovers`]);
//! - `mandatory` — обязательные шаги проверки, задания CI и тесты-сторожа на месте ([`mandatory`]).
//!
//! Первые пять правил работают храповиком: нынешние нарушения лежат в `exceptions.txt`, и список
//! может только уменьшаться. У `channel` и `irreversible` свой список, `lawful.txt`: это не долги, а хозяева таких мест, и новый
//! виден сразу.

pub mod bypass;
mod channels;
pub mod crates;
mod disk;
pub mod frame;
mod homes;
pub mod ignored;
mod irreversible;
pub mod layers;
mod leftovers;
pub mod lexer;
pub mod mandatory;
pub mod paths;
pub mod ratchet;
pub mod services;
pub mod source;
pub mod window;
mod writers;

use anyhow::Result;
use std::{fmt, path::Path};

/// Что сломано и где: сообщение само говорит, что делать.
pub struct Problem {
    pub rule: &'static str,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "[{}] {}", self.rule, self.message)
    }
}

/// Можно ли `cargo metadata` переписать `Cargo.lock`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lockfile {
    /// Обычная проверка: расхождение манифестов с замком — ошибка.
    MustMatch,
    /// Копия с намеренной поломкой: замок обновляется без сети.
    MayChange,
}

/// Предупреждение для отчёта, когда без сети виден только граф этой системы.
pub const HOST_ONLY_NOTE: &str = "зависимости крейтов проверены только для этой системы: крейты других \
     не скачаны (`cargo fetch`), полный граф проверяет CI";

pub struct Report {
    pub problems: Vec<Problem>,
    /// Всех ли систем зависимости проверены.
    pub graph: crates::Graph,
    /// Крейты из контрактов, которых ещё нет: их правила включатся сами.
    pub waiting_crates: Vec<&'static str>,
}

pub fn check(root: &Path, lockfile: Lockfile) -> Result<Report> {
    let workspace = crates::Workspace::read(root, lockfile)?;
    let program = source::load_program(root)?;
    let engine = source::load_engine(root)?;
    let document = source::load_document(root)?;
    let mut problems = Vec::new();
    let mut findings = Vec::new();
    layers::check(&program, &engine, &document, &mut findings, &mut problems);
    services::check(&program, &document, &mut findings);
    frame::check(root, &program, &mut problems)?;
    // Владельцы записи живут и в документе, и в программе, а обойти их может и движок: методы и обходы ищутся везде.
    let everything = [program, engine, document].concat();
    bypass::check(&everything, &mut findings, &mut problems);
    // Упавший поток и потерянный файл бывают в любом крейте.
    let everything = [everything, source::load_the_rest(&workspace)?].concat();
    channels::check(&everything, &mut findings);
    irreversible::check(&everything, &mut findings);
    workspace.check(&mut findings, &mut problems);
    window::check(root, &mut problems)?;
    ratchet::compare(root, &findings, &mut problems)?;
    ignored::check(root, &workspace, &mut problems)?;
    leftovers::check(&workspace, &mut problems)?;
    homes::check(&workspace, &mut problems)?;
    disk::check(&workspace, &mut problems)?;
    mandatory::check(root, &mut problems)?;
    Ok(Report {
        problems,
        graph: workspace.graph,
        waiting_crates: workspace.waiting(),
    })
}
