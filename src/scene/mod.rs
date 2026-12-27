//! Сборка сцены сценарием на JavaScript, без окна.
//!
//! Проба для будущего агента (`docs/motion.md`): тот же путь — сценарий, шаги, обычные команды редактора —
//! позже получит MCP. Результат ничем не отличается от собранного руками: те же клипы, ключи и движения.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `words.js` | Слова, которыми говорит сценарий; каждое записывает шаг |
//! | `steps` | Шаги, прочитанные из записанного |
//! | `build` | Шаги становятся командами редактора |
//! | `values`, `shapes`, `titles`, `motions` | Значения и имена сценария на языке документа |
//! | `handbook` | Справка для того, кто пишет сценарий, из тех же описаний ручек |
//! | `materials` | Файлы: видео, фото, SVG, слежение |
mod build;
mod handbook;
mod materials;
mod motions;
mod shapes;
mod steps;
#[cfg(test)]
mod tests;
mod titles;
mod values;

use crate::{
    identity::SystemIdentities,
    model::{
        identity::{IdentitySource, ProjectIdentity},
        project::Project,
        time::Time,
    },
    preferences::DrawingSettings,
    project_file::{AtomicProjectWriter, ProjectRecord, save_document},
    refusal_words::write_error_text,
};
use scripting::{Limits, Script};
use std::{
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};

/// Ключ запуска: `--build-scene сценарий.js проект.fcreator`; без файлов печатает справку.
pub(crate) const HELPER_FLAG: &str = "--build-scene";

const WORDS: &str = include_str!("words.js");
/// Сценарий только записывает шаги, поэтому дольше работает лишь зациклившийся. Не настройка, а защита.
const LIMITS: Limits = Limits {
    time: Duration::from_secs(5),
    memory_bytes: 256 << 20,
};

/// То, чего сценарий не назвал. Обычные значения знает программа, а сборщик своих не заводит.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Usual {
    /// Сколько стоят титр, фигура и рисунок.
    pub(crate) length: Time,
    pub(crate) drawings: DrawingSettings,
}

/// Собирает проект по сценарию и пишет рядом, сколько на это ушло.
pub(crate) fn run_helper(arguments: &[String], usual: Usual) -> ExitCode {
    let [script, project] = arguments else {
        // Без файлов ключ рассказывает, какими словами говорит сценарий.
        println!("{}", handbook::handbook());
        return ExitCode::SUCCESS;
    };
    match build_file(Path::new(script), Path::new(project), usual) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{script}: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn build_file(script: &Path, project: &Path, usual: Usual) -> Result<String, String> {
    let source = std::fs::read_to_string(script).map_err(|error| error.to_string())?;
    // Пути в проекте полные: открыть его можно из любой папки.
    let folder = script.canonicalize().map_err(|error| error.to_string())?;
    let started = Instant::now();
    let built = built_by(&source, folder.parent().unwrap_or(&folder), usual)?;
    let spent = started.elapsed().as_millis();
    let identity = ProjectIdentity::new(SystemIdentities.fresh());
    let record = ProjectRecord::of_project(&built, Some(identity));
    save_document(record, project, &AtomicProjectWriter::new())
        .map_err(|error| write_error_text(&error))?;
    let clips: usize = built.tracks().iter().map(|track| track.clips().len()).sum();
    let lines = source.lines().filter(|line| !line.trim().is_empty());
    Ok(format!(
        "{} lines, {} characters → {clips} clips on {} tracks in {spent} ms",
        lines.count(),
        source.chars().count(),
        built.tracks().len(),
    ))
}

/// Проект по тексту сценария. Пути файлов считаются от `folder`.
fn built_by(source: &str, folder: &Path, usual: Usual) -> Result<Project, String> {
    let script = Script {
        words: WORDS,
        source,
        result: "steps",
    };
    let steps = scripting::run(script, LIMITS).map_err(|error| error.to_string())?;
    let steps = serde_json::from_str(&steps).map_err(|error| error.to_string())?;
    build::build(steps, folder, usual).map_err(|refused| {
        let reasons: Vec<_> = refused.iter().map(ToString::to_string).collect();
        reasons.join("\n")
    })
}
