//! Окно как заказчик служб: просит тем же действием, что и чужая программа, а дальше спрашивает, как дела.
//!
//! Двигает работу не окно, и даже просьбу составляют не в его потоке: [`Clerk`](crate::session::works::Clerk). Отказать в работе и не справиться
//! с ней для окна одно и то же: и то и другое — [`JobState::Failed`].
use super::WindowController;
use crate::{
    identity::SystemIdentities,
    model::{identity::IdentitySource as _, ids::ClipId, ids::MediaId},
    session::works::Ticket,
    ui::notices,
};
use kernel::ProjectTurn;
use operations::wire::ids::Numbered;
use protocol::{
    Action, Job, JobState, OperationId, Refusal, RefusalCode, Request, RequestId, ServerMessage,
    Value,
};
use serde::Serialize;

impl WindowController {
    /// Просит службу взяться за дело. Просьба относится к проекту, который сейчас на экране: пока её составят, могут открыть другой, и тогда
    /// её не примут.
    pub fn order(&self, action: &str, input: &impl Serialize) -> Ticket {
        let failed = |why: String| {
            eprintln!("Окно не заказало {action}: {why}");
            Ticket::refused(Refusal::new(RefusalCode::Failed))
        };
        let input = match serde_json::to_value(input) {
            Ok(input) => input,
            Err(error) => return failed(error.to_string()),
        };
        // Каждая просьба новая: повторов у окна не бывает.
        let operation = OperationId::new(format!("window:{}", SystemIdentities.fresh()));
        match operation {
            Ok(operation) => self.clerk.ask(Action {
                operation,
                seen: Some(self.sight.event),
                action: action.to_owned(),
                input,
            }),
            Err(error) => failed(format!("{error:?}")),
        }
    }

    /// Как дела у просьбы и у работы, которая из неё вышла.
    pub fn work_state(&self, work: &Ticket) -> JobState {
        work.state(&self.session, self.link)
    }

    /// Останавливает работу. Кончилась сама — останавливать нечего.
    pub fn stop_work(&self, work: &Ticket) {
        work.give_up(&self.session, self.link);
    }

    /// Почему работа кончилась ничем. Имён в отказе нет, только номера: у заказчика может не быть права на них. Окно же узнаёт предмет по
    /// номеру и называет его человеку.
    pub fn refusal_text(&self, refusal: &Refusal) -> String {
        notices::work_refusal_text(refusal, self.subject_of(refusal).as_deref())
    }

    /// Имя файла или клипа, о котором отказ.
    fn subject_of(&self, refusal: &Refusal) -> Option<String> {
        let document = self.stored_document();
        let media = numbered::<MediaId>(refusal, "media");
        if let Some(source) = media.and_then(|media| document.media_source(media)) {
            return Some(source.name().to_owned());
        }
        let clip = numbered::<ClipId>(refusal, "clip")?;
        let mut clips = document.clips_everywhere();
        Some(clips.find(|own| own.id() == clip)?.name().to_owned())
    }

    /// Который проект открыт: заказанное для прежнего к новому не относится.
    pub fn project_turn(&self) -> ProjectTurn {
        self.sight.project
    }

    /// Работы, которые кончились с прошлого раза, чьи бы они ни были.
    pub fn take_ended_works(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.ended_works)
    }

    /// Часть новостей потерялась: окно за ними не успевало. О каких работах они были, уже не узнать, поэтому концом считают все, которые ядро
    /// ещё помнит: узнать о конце второй раз безвредно, а не узнать вовсе — нет.
    pub(super) fn recall_ended_works(&mut self) {
        match self
            .session
            .handle(self.link, RequestId(0), Request::Situation)
        {
            ServerMessage::Situation { situation, .. } => {
                let ended = situation.jobs.into_iter();
                self.ended_works = ended.filter(|job| job.state.is_over()).collect();
            }
            other => eprintln!("Работы не перечитались: {other:?}"),
        }
    }
}

/// Номер предмета этого вида, если отказ его назвал.
fn numbered<Id: Numbered>(refusal: &Refusal, detail: &str) -> Option<Id> {
    let name = refusal.details.get(detail).and_then(Value::as_str)?;
    Id::of_name(&name.parse().ok()?)
}
