//! Окно как заказчик служб: просит тем же действием, что и чужая программа, и узнаёт о работе по её номеру.
//!
//! Двигает работу не окно. Здесь только спрашивают, как она: ход рисуют, а о конце говорят словами `notices::work_refusal_text`.
use super::WindowController;
use crate::{identity::SystemIdentities, model::identity::IdentitySource as _};
use kernel::ProjectTurn;
use protocol::{
    Action, Job, JobId, JobState, OperationId, Refusal, RefusalCode, Request, RequestId,
    ServerMessage, Value,
};
use serde::Serialize;

impl WindowController {
    /// Просит службу взяться за дело и отдаёт номер работы. Просьба относится к тому, что сейчас на экране.
    pub fn order(&self, action: &str, input: &impl Serialize) -> Result<JobId, Refusal> {
        let failed = |why: String| {
            eprintln!("Окно не заказало {action}: {why}");
            Refusal::new(RefusalCode::Failed)
        };
        let input = serde_json::to_value(input).map_err(|error| failed(error.to_string()))?;
        // Каждая просьба новая: повторов у окна не бывает.
        let operation = OperationId::new(format!("window:{}", SystemIdentities.fresh()));
        let operation = operation.map_err(|error| failed(format!("{error:?}")))?;
        let request = Request::Act(Action {
            operation,
            seen: Some(self.sight.event),
            action: action.to_owned(),
            input,
        });
        match self.session.handle(self.link, RequestId(0), request) {
            ServerMessage::Done { output, .. } => {
                let job = output.get("job").and_then(Value::as_u64);
                job.map(JobId)
                    .ok_or_else(|| failed("ответ без номера".into()))
            }
            ServerMessage::Refused { refusal, .. } => Err(refusal),
            other => Err(failed(format!("{other:?}"))),
        }
    }

    /// Как дела у работы. Забытая ядром — всё равно что отменённая: сказать о ней нечего.
    pub fn work_state(&self, job: JobId) -> JobState {
        let known = self.session.job(self.link, job);
        known.map_or(JobState::Cancelled, |job| job.state)
    }

    /// Останавливает работу. Кончилась сама — останавливать нечего.
    pub fn stop_work(&self, job: JobId) {
        if let Err(refusal) = self.session.cancel_job(self.link, job) {
            eprintln!("Работу не остановить: {:?}", refusal.reason);
        }
    }

    /// Который проект открыт: заказанное для прежнего к новому не относится.
    pub fn project_turn(&self) -> ProjectTurn {
        self.sight.project
    }

    /// Работы, которые кончились с прошлого раза, чьи бы они ни были.
    pub fn take_ended_works(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.ended_works)
    }
}
