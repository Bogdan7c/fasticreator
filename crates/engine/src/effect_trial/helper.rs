//! Процесс-помощник: один раз рисует незнакомый эффект и записывает, чем это кончилось.
//!
//! Итог записывает он сам, а не редактор: закрытый посреди пробы редактор не оставит метку,
//! из-за которой исправный эффект выглядел бы опасным.
use super::{
    Outcome, Refusal,
    process::PATIENCE,
    records::{Attempt, Record, Records},
};
use crate::helper_channel::end_now;
use effect_catalog::{Effect, EffectFiles};
use media_engine::{
    Gpu, Validation,
    render::trial::{TrialFailure, try_out},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, process::ExitCode, sync::Arc};

/// Задание помощнику.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct TrialTask {
    description: String,
    shaders: BTreeMap<String, String>,
    /// Чьей меткой пометить начало.
    attempt: Attempt,
    pub(super) records: Records,
}

impl TrialTask {
    pub(super) fn new(effect: &Effect, attempt: Attempt, records: Records) -> Self {
        let files = effect.files();
        let shaders = files.shaders.iter();
        Self {
            description: files.description.clone(),
            shaders: shaders
                .map(|(name, text)| (name.clone(), text.as_ref().to_owned()))
                .collect(),
            attempt,
            records,
        }
    }

    fn effect(&self) -> Result<Effect, String> {
        let shaders = self.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_str()));
        let files = EffectFiles::new(&self.description, shaders);
        Effect::from_files(files).map_err(|error| error.to_string())
    }
}

/// Проводит одну пробу по заданию из stdin.
pub fn run() -> ExitCode {
    let watched = std::thread::Builder::new()
        .name("effect-patience".into())
        .spawn(|| {
            // Вход закрыт с самого начала: пробу доводят до конца и без редактора, чтобы осталась не метка, а итог. Но зависшую убить было бы уже некому.
            std::thread::sleep(PATIENCE);
            end_now()
        });
    let watched = watched.map_err(|error| error.to_string());
    match watched
        .and_then(|_| read_task())
        .and_then(|task| perform(&task))
    {
        Ok(()) => ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("effect: проба не состоялась: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn read_task() -> Result<TrialTask, String> {
    serde_json::from_reader(std::io::stdin().lock()).map_err(|error| error.to_string())
}

pub(super) fn perform(task: &TrialTask) -> Result<(), String> {
    let effect = Arc::new(task.effect()?);
    let fingerprint = effect.fingerprint();
    let text = |error: std::io::Error| error.to_string();
    let _lock = task.records.lock().map_err(text)?;
    match task.records.read(fingerprint).map_err(text)? {
        // Пока ждали очереди, тот же эффект проверил другой помощник.
        Some(Record::Finished(_)) => return Ok(()),
        // Или начал и сорвался. Что об этом думать, решает окно, а эффект, который роняет помощников, второй раз не запускают.
        Some(Record::Started(_)) => return Err("another check has left its mark".to_owned()),
        None => {}
    }
    let gpu = Gpu::headless(Validation::from_environment()).map_err(|error| error.to_string())?;
    task.records
        .write(fingerprint, &Record::Started(task.attempt))
        .map_err(text)?;
    let outcome = match try_out(&gpu, &effect) {
        Ok(cost) => Outcome::Passed(cost),
        Err(TrialFailure::Unfit { file, line, reason }) => {
            eprintln!("effect: ошибка в {file}: {reason}");
            Outcome::Refused(Refusal::Broken { file, line, reason })
        }
        Err(TrialFailure::Disrupted(error)) => {
            eprintln!("effect: проба {} сорвана: {error}", effect.id().as_str());
            Outcome::Refused(Refusal::Interrupted)
        }
    };
    task.records
        .write(fingerprint, &Record::Finished(outcome))
        .map_err(text)
}
