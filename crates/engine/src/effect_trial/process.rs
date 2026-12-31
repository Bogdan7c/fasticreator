//! Сторона редактора: запускает помощника, ждёт его и читает итог с диска.
use super::{
    HELPER_FLAG, Judge, Outcome, Refusal,
    helper::TrialTask,
    records::{Record, Records},
};
use crate::cache_folder::{cache_folder, share_cache_home};
use crate::journal::{self, Helper, HelperIs};
use effect_catalog::Effect;
use media_engine::Gpu;
use std::{
    ffi::OsString,
    io::Write,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const RECORDS_FOLDER: &str = "effect-trials";
/// Своя же программа. Ссылка ядра верна, даже если файл программы заменили после запуска.
const THIS_PROGRAM: &str = "/proc/self/exe";
/// Проба исправного эффекта занимает секунды; запас — на сборку длинного шейдера и на очередь. Сам помощник ждёт себя столько же: редактора к тому мигу могло
/// уже не быть.
pub(super) const PATIENCE: Duration = Duration::from_secs(90);
const EXIT_CHECK_INTERVAL: Duration = Duration::from_millis(20);

/// Проба в отдельном процессе: сбой видеокарты завершит его, а не редактор.
pub struct HelperJudge {
    program: OsString,
    arguments: Vec<OsString>,
    records: Records,
    patience: Duration,
}

impl HelperJudge {
    /// `gpu` — видеокарта, на которой эффект потом будут рисовать.
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            program: THIS_PROGRAM.into(),
            arguments: vec![HELPER_FLAG.into()],
            records: Records::new(cache_folder(RECORDS_FOLDER), &gpu.card()),
            patience: PATIENCE,
        }
    }

    fn try_judge(&self, effect: &Effect) -> std::io::Result<Outcome> {
        let fingerprint = effect.fingerprint();
        let known = self.records.read(fingerprint).unwrap_or_else(|error| {
            // Испорченный итог не повод отказать эффекту: проба пройдёт заново.
            eprintln!("effect: итог пробы не прочитан: {error}");
            None
        });
        match known {
            Some(Record::Finished(outcome)) => return Ok(outcome),
            // Метка без живого помощника: прошлая проба сорвалась вместе с ним.
            Some(Record::Started) if !self.records.is_busy()? => {
                return self.interrupted(effect);
            }
            Some(Record::Started) | None => {}
        }
        let story = journal::helper(Helper::EffectTrial);
        let ran = self.run_helper(effect);
        let record = ran.and_then(|()| self.records.read(fingerprint));
        // Отказать незнакомому эффекту — тоже сделанная работа. Плохо, когда помощник не сказал ничего, не запустился или итог его
        // не прочесть: о каждом таком случае сказано раньше, чем ошибка уйдёт дальше.
        story.is_over(match &record {
            Ok(Some(Record::Finished(_))) => HelperIs::Done,
            Ok(Some(Record::Started) | None) | Err(_) => HelperIs::Failed,
        });
        match record? {
            Some(Record::Finished(outcome)) => Ok(outcome),
            Some(Record::Started) => self.interrupted(effect),
            None => Err(std::io::Error::other("the checker did not start")),
        }
    }

    fn interrupted(&self, effect: &Effect) -> std::io::Result<Outcome> {
        let outcome = Outcome::Refused(Refusal::Interrupted);
        let record = Record::Finished(outcome.clone());
        self.records.write(effect.fingerprint(), &record)?;
        Ok(outcome)
    }

    fn run_helper(&self, effect: &Effect) -> std::io::Result<()> {
        let task = serde_json::to_vec(&TrialTask::new(effect, self.records.clone()))?;
        let mut child = share_cache_home(&mut Command::new(&self.program))
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            // Жалобы драйвера остаются в терминале редактора.
            .stderr(Stdio::inherit())
            .spawn()?;
        // Канал закрывается сразу после задания: помощник читает его до конца.
        let handed_over = child
            .stdin
            .take()
            .map_or(Ok(()), |mut input| input.write_all(&task));
        if let Err(error) = handed_over {
            // Что случилось, скажет итог на диске: помощник умер раньше, чем дочитал задание.
            eprintln!("effect: задание не передано: {error}");
        }
        self.wait(&mut child)
    }

    fn wait(&self, child: &mut Child) -> std::io::Result<()> {
        let deadline = Instant::now() + self.patience;
        while child.try_wait()?.is_none() {
            if Instant::now() >= deadline {
                child.kill()?;
                child.wait()?;
                break;
            }
            std::thread::sleep(EXIT_CHECK_INTERVAL);
        }
        Ok(())
    }
}

impl Judge for HelperJudge {
    fn judge(&self, effect: &Effect) -> Outcome {
        self.try_judge(effect).unwrap_or_else(|error| {
            eprintln!("effect: проба не состоялась: {error}");
            Outcome::Refused(Refusal::NotStarted(error.to_string()))
        })
    }

    fn forget(&self, effect: &Effect) {
        if let Err(error) = self.records.forget(effect.fingerprint()) {
            eprintln!("effect: прежний итог не удалён: {error}");
        }
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
