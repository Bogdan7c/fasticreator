//! Действия вне документа и долгие работы.
use crate::{Client, Error};
use protocol::{
    Action, Job, JobId, ProjectOpened, ProjectSaved, Refusal, RefusalCode, Request, ServerMessage,
    Value,
};
use serde_json::json;

/// Действия, после которых открыт другой проект. Имена — из списка возможностей редактора.
const REPLACING: [&str; 2] = ["project.open", "project.new"];
/// Действия, после которых у открытого проекта может быть новая личность.
const SAVING: [&str; 2] = ["project.save", "project.save_as"];

impl Client {
    /// Делает что-то вне документа: сохраняет, открывает, выводит. Завелась долгая работа — в ответе её номер, `job`.
    pub fn act(&self, action: &str, input: Value) -> Result<Value, Error> {
        // О каком проекте просьба, решено здесь: повторы уйдут с тем же.
        let basis = self.link.basis();
        let action = Action {
            operation: self.new_operation()?,
            seen: Some(basis.seen()),
            action: action.to_owned(),
            input,
        };
        let replaces_project = REPLACING.contains(&action.action.as_str());
        let saves = SAVING.contains(&action.action.as_str());
        let (answer, kernel) = self.ask_naming_the_kernel(Request::Act(action), &basis)?;
        let ServerMessage::Done { output, .. } = answer else {
            return Err(Error::Unexpected);
        };
        if replaces_project {
            // Ответ называет событие самой смены: о ней программа теперь знает, о поздней чужой — ещё нет.
            let opened: ProjectOpened =
                serde_json::from_value(output.clone()).map_err(|_| Error::Unexpected)?;
            let ProjectOpened { event, project } = opened;
            self.link.program_knows(&kernel, event, project);
        }
        if saves {
            // `null` — пока писали, проект сменили: о смене расскажет разрыв.
            let saved: Option<ProjectSaved> =
                serde_json::from_value(output.clone()).map_err(|_| Error::Unexpected)?;
            if let Some(ProjectSaved { event, project }) = saved {
                self.link.project_named(&kernel, event, project);
            }
        }
        Ok(output)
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
            let jobs = self.situation_for_library()?.0.jobs;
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
