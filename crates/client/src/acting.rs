//! Действия вне документа и долгие работы.
use crate::{Client, Error};
use protocol::{Action, Job, JobId, Refusal, RefusalCode, Request, ServerMessage, Value};
use serde_json::json;

impl Client {
    /// Делает что-то вне документа: сохраняет, открывает, выводит. Завелась долгая работа — в ответе её номер, `job`.
    pub fn act(&self, action: &str, input: Value) -> Result<Value, Error> {
        let action = Action {
            operation: self.new_operation()?,
            seen: Some(self.link.told_up_to()),
            action: action.to_owned(),
            input,
        };
        match self.ask(Request::Act(action))? {
            ServerMessage::Done { output, .. } => Ok(output),
            _ => Err(Error::Unexpected),
        }
    }

    pub fn cancel_job(&self, job: JobId) -> Result<(), Error> {
        self.act("job.cancel", json!({ "job": job })).map(drop)
    }

    /// Ждёт конца работы и рассказывает о её ходе. Чем она кончилась, сказано в [`Job::state`]: отменённая и сорвавшаяся —
    /// тоже конец.
    pub fn wait_for_job(&self, job: JobId, mut changed: impl FnMut(&Job)) -> Result<Job, Error> {
        let heard = self.link.watch_job(job)?;
        let done = self.follow_job(job, heard, &mut changed);
        self.link.forget_job(job);
        done
    }

    fn follow_job(
        &self,
        job: JobId,
        mut heard: u64,
        changed: &mut impl FnMut(&Job),
    ) -> Result<Job, Error> {
        loop {
            let gaps = self.link.gaps();
            let jobs = self.situation()?.jobs;
            let known = jobs.into_iter().find(|known| known.id == job);
            let mut now = known.ok_or_else(|| forgotten(job))?;
            loop {
                changed(&now);
                if now.state.is_over() {
                    return Ok(now);
                }
                match self.link.next_word_of(job, gaps, &mut heard)? {
                    Some(word) => now = word,
                    // События рвались: спрашивают заново.
                    None => break,
                }
            }
        }
    }
}

/// Работа кончилась давно, или её не было вовсе: ядро говорит об этом одинаково.
fn forgotten(job: JobId) -> Error {
    let refusal = Refusal::new(RefusalCode::NotFound).because("job.forgotten");
    refusal.with("job", job.0).into()
}
