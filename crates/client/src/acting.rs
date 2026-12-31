//! Действия вне документа и долгие работы.
use crate::{Client, Error, link::Basis};
use protocol::{
    Action, EventNumber, Job, JobId, ProjectOpened, ProjectSaved, Refusal, RefusalCode, Request,
    ServerMessage, Value,
};
use serde_json::json;

/// Действия, после которых открыт другой проект. Имена — из списка возможностей редактора.
const REPLACING: [&str; 2] = ["project.open", "project.new"];
/// Действия, после которых у открытого проекта может быть новая личность.
const SAVING: [&str; 2] = ["project.save", "project.save_as"];

/// Принятый заказ.
#[derive(Clone, Debug, PartialEq)]
pub struct Ordered {
    pub job: JobId,
    /// Весь ответ: у скачивания в нём, например, лицензия и размер каждой модели.
    pub told: Value,
}

/// Принятый заказ из нескольких работ.
#[derive(Clone, Debug, PartialEq)]
pub struct OrderedAll {
    /// По одной на каждую часть просьбы, в том же порядке. Кончаются они сами по себе.
    pub jobs: Vec<JobId>,
    /// Весь ответ.
    pub told: Value,
}

impl Client {
    /// Делает что-то вне документа: сохраняет, открывает, выводит. Завелась долгая работа — в ответе её номер, `job`.
    pub fn act(&self, action: &str, input: Value) -> Result<Value, Error> {
        // О каком проекте просьба, решено здесь: повторы уйдут с тем же.
        self.act_on_basis(self.link.basis(), action, input)
    }

    /// То же, но увиденное называет сама программа: `seen` — событие из того [`situation`](Self::situation) или ответа на открытие
    /// ([`ProjectOpened::event`]), по которому она решала. Сменили проект после него — дело не исполнят, что бы программа ни
    /// прочла с тех пор. Так называют решения, принятые не в миг просьбы, например выбросить несохранённое.
    pub fn act_seeing(
        &self,
        seen: EventNumber,
        action: &str,
        input: Value,
    ) -> Result<Value, Error> {
        self.act_on_basis(self.link.basis().naming(seen), action, input)
    }

    fn act_on_basis(&self, basis: Basis, action: &str, input: Value) -> Result<Value, Error> {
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
            let ProjectOpened { event, project, .. } = opened;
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

    /// Заказывает долгую работу: «sound.balance», «models.fetch», «media.source.relink». Чем она кончится, скажет
    /// [`wait_for_job`](Self::wait_for_job).
    pub fn order(&self, action: &str, input: Value) -> Result<Ordered, Error> {
        let told = self.act(action, input)?;
        let job = told["job"].as_u64().ok_or(Error::Unexpected)?;
        Ok(Ordered {
            job: JobId(job),
            told,
        })
    }

    /// То же для действия, из которого выходит несколько работ: их завели все. Чем кончится каждая, скажет
    /// [`wait_for_job`](Self::wait_for_job).
    pub fn order_all(&self, action: &str, input: Value) -> Result<OrderedAll, Error> {
        let told = self.act(action, input)?;
        let jobs = told["jobs"].as_array().ok_or(Error::Unexpected)?;
        let jobs = jobs.iter().map(|job| job.as_u64().map(JobId));
        let jobs: Option<Vec<JobId>> = jobs.collect();
        Ok(OrderedAll {
            jobs: jobs.ok_or(Error::Unexpected)?,
            told,
        })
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
        // Спрашивают о работе и без перемен: повторять программе то же самое незачем.
        let mut told: Option<Job> = None;
        loop {
            let gaps = self.link.gaps();
            let jobs = self.situation_for_library()?.0.jobs;
            let known = jobs.into_iter().find(|known| known.id == job);
            let mut now = known.ok_or_else(|| forgotten(job))?;
            loop {
                if told.as_ref() != Some(&now) {
                    changed(&now);
                    told = Some(now.clone());
                }
                if now.state.is_over() {
                    return Ok(now);
                }
                match self.link.next_word_of(job, gaps, &mut heard)? {
                    Some(word) => now = word,
                    // События рвались или давно тихо: спрашивают заново.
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
