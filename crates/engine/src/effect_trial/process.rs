//! Сторона редактора: запускает помощника, ждёт его и читает итог с диска.
use super::{
    HELPER_FLAG, Judge, Outcome, Refusal, Stopped,
    helper::TrialTask,
    records::{Attempt, Claim, Record, Records, TrialLock},
};
use crate::{
    cache_folder::{cache_folder, share_cache_home},
    helpers::Nurse,
    journal::{self, Helper, HelperIs},
};
use effect_catalog::Effect;
use media_engine::Gpu;
use std::{
    ffi::OsString,
    io::{self, Write},
    process::{Command, Stdio},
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
#[derive(Clone)]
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

    /// Процесс настоящий, а вместо помощника — сценарий оболочки, который прочитал задание. `$record` — файл итога этого эффекта, `mark` ставит метку этой попытки,
    /// `$runs` — по строке на запуск.
    #[cfg(any(test, feature = "test-support"))]
    #[expect(clippy::expect_used, reason = "это часть тестов")]
    pub fn by_script(folder: &std::path::Path, effect: &Effect, script: &str) -> Self {
        let records = Records::new(folder.to_owned(), "Test card (RADV) 1/2");
        // Папка появляется вместе с первой записью, а сценарий пишет в неё сам.
        let record = records.path(effect.fingerprint());
        if let Some(own) = record.parent() {
            std::fs::create_dir_all(own).expect("папка проверки создаётся");
        }
        let script = format!(
            r#"attempt=$(sed 's/.*"attempt":\([0-9]*\).*/\1/'); record='{}'; runs='{}'; echo run >> "$runs"
            mark() {{ echo "{{\"started\":$attempt}}" > "$record"; }}
            {script}"#,
            record.display(),
            folder.join("runs").display()
        );
        Self {
            program: "sh".into(),
            arguments: vec!["-c".into(), script.into()],
            records,
            patience: Duration::from_secs(20),
        }
    }

    /// `None` — ждать перестали.
    fn try_judge(&self, effect: &Effect, nurse: &dyn Nurse) -> io::Result<Option<Outcome>> {
        let fingerprint = effect.fingerprint();
        // Готовый итог сам собой не меняется, и ради него замка не берут.
        if let Some(Record::Finished(outcome)) = self.records.read(fingerprint)? {
            return Ok(Some(outcome));
        }
        let Some(claim) = until_given(nurse, || self.records.claim(fingerprint))? else {
            return Ok(None);
        };
        loop {
            // Пока ждали права, об эффекте могло решить другое окно.
            match claim.read()? {
                Some(Record::Finished(outcome)) => return Ok(Some(outcome)),
                None => return self.try_anew(effect, &claim, nurse),
                Some(Record::Started(_)) => {}
            }
            // Метка без хозяина: её окна больше нет. А помощник того окна мог остаться, и тогда его итога ждут.
            let Some(_card) = self.wait_for_card(nurse)? else {
                return Ok(None);
            };
            if let Some(Record::Started(_)) = claim.read()? {
                // Видеокарта свободна, а итога нет: прошлая проба сорвалась вместе с помощником.
                return claim
                    .finish(Outcome::Refused(Refusal::Interrupted))
                    .map(Some);
            }
        }
    }

    /// Ждёт, пока чужая проба отпустит видеокарту. Дольше своего срока помощник её не держит.
    fn wait_for_card(&self, nurse: &dyn Nurse) -> io::Result<Option<TrialLock>> {
        let deadline = Instant::now() + self.patience;
        until_given(nurse, || match self.records.try_lock()? {
            None if Instant::now() >= deadline => {
                Err(io::Error::other("another check takes too long"))
            }
            card => Ok(card),
        })
    }

    fn try_anew(
        &self,
        effect: &Effect,
        claim: &Claim<'_>,
        nurse: &dyn Nurse,
    ) -> io::Result<Option<Outcome>> {
        let attempt = Attempt::new();
        let story = journal::helper(Helper::EffectTrial);
        let ran = self.run_helper(effect, attempt, nurse);
        let record = match ran {
            Ok(()) => claim.read(),
            // За помощником не уследили: он уже убит, и виноват в этом не эффект.
            Err(error) => claim.withdraw(attempt).and(Err(error)),
        };
        // Не ждут уже, а итога нет: помощника остановили, и винить в этом некого.
        let is_stopped =
            !matches!(&record, Ok(Some(Record::Finished(_))) | Err(_)) && !nurse.keeps_waiting();
        // Отказать незнакомому эффекту — тоже сделанная работа. Плохо, когда помощник не сказал ничего, не запустился или итог его
        // не прочесть: о каждом таком случае сказано раньше, чем ошибка уйдёт дальше.
        story.is_over(match &record {
            Ok(Some(Record::Finished(_))) => HelperIs::Done,
            _ if is_stopped => HelperIs::Cancelled,
            Ok(Some(Record::Started(_)) | None) | Err(_) => HelperIs::Failed,
        });
        match record? {
            // Успел и закончить: итог честный, даже если ждать его уже перестали.
            Some(Record::Finished(outcome)) => Ok(Some(outcome)),
            _ if is_stopped => claim.withdraw(attempt).map(|()| None),
            Some(Record::Started(own)) if own == attempt => claim
                .finish(Outcome::Refused(Refusal::Interrupted))
                .map(Some),
            // Метка чужая или её нет: до этого эффекта наш помощник не дошёл.
            Some(Record::Started(_)) | None => Err(io::Error::other("the checker did not start")),
        }
    }

    /// Возвращается, когда помощника уже нет: вышел сам, вышел его срок или ждать перестали.
    fn run_helper(&self, effect: &Effect, attempt: Attempt, nurse: &dyn Nurse) -> io::Result<()> {
        let task = TrialTask::new(effect, attempt, self.records.clone());
        let task = serde_json::to_vec(&task)?;
        let mut command = Command::new(&self.program);
        share_cache_home(&mut command)
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            // Жалобы драйвера остаются в терминале редактора.
            .stderr(Stdio::inherit());
        let mut helper = nurse.start(&mut command)?;
        // Канал закрывается сразу после задания: помощник читает его до конца.
        let handed_over = helper
            .take_input()
            .map_or(Ok(()), |mut input| input.write_all(&task));
        if let Err(error) = handed_over {
            // Что случилось, скажет итог на диске: помощник умер раньше, чем дочитал задание.
            eprintln!("effect: задание не передано: {error}");
        }
        // Сам помощник молчит до конца пробы, поэтому признаки жизни подаёт тот, кто его ждёт: пока процесс жив и срок не вышел.
        let deadline = Instant::now() + self.patience;
        while !helper.is_over()? && Instant::now() < deadline && nurse.keeps_waiting() {
            std::thread::sleep(EXIT_CHECK_INTERVAL);
        }
        Ok(())
    }
}

impl Judge for HelperJudge {
    fn judge(&self, effect: &Effect, nurse: &dyn Nurse) -> Result<Outcome, Stopped> {
        let judged = self.try_judge(effect, nurse).unwrap_or_else(|error| {
            eprintln!("effect: проба не состоялась: {error}");
            let refusal = Refusal::NotStarted(error.to_string());
            Some(Outcome::Refused(refusal))
        });
        judged.ok_or(Stopped)
    }

    fn forget(&self, effect: &Effect) {
        let claim = self.records.claim(effect.fingerprint());
        // Право у другого окна: оно решает об этом эффекте прямо сейчас, и его ответ будет свежее просьбы.
        let forgotten = claim.and_then(|claim| claim.map_or(Ok(()), |claim| claim.forget()));
        if let Err(error) = forgotten {
            eprintln!("effect: прежний итог не удалён: {error}");
        }
    }
}

/// Просит, пока не дадут. `None` — ждать перестали.
fn until_given<Given>(
    nurse: &dyn Nurse,
    mut ask: impl FnMut() -> io::Result<Option<Given>>,
) -> io::Result<Option<Given>> {
    loop {
        if let Some(given) = ask()? {
            return Ok(Some(given));
        }
        if !nurse.keeps_waiting() {
            return Ok(None);
        }
        std::thread::sleep(EXIT_CHECK_INTERVAL);
    }
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
