//! Другой проект под теми же клиентами и ветка, которой больше нет.
use super::Hub;
use crate::{
    events::{Cause, News},
    jobs::{PROJECT_INPUT, ResultIs},
    leases::LeaseEnd,
    reasons,
    time::Now,
};
use protocol::{
    EventBody, EventNumber, JobState, ProjectId, Refusal, RefusalCode, Renaming, VariantId,
};

impl Hub {
    /// Открыт другой проект. Подключения и права остаются (права на отдельные ветки — только у того, чьи это ветки), а всё, что держалось на
    /// прежнем документе, кончается: жесты, аренды, показ, непрочитанные новости, ответы владельца и работы, которые считали для него. Видео,
    /// которое пишут по своему снимку, и скачивание идут дальше. Каждый подписчик узнаёт об этом разрывом с именем нового проекта.
    ///
    /// У перемены свой номер события: иначе вернувшийся клиент, который прочитал всё до неё, ничего бы не заметил.
    pub fn replace_project(&mut self, project: &ProjectId, now: Now) -> EventNumber {
        let now = self.advance(now);
        for client in self.clients.iter_mut() {
            let id = client.id;
            let gestures = std::mem::take(&mut client.gestures).into_keys();
            self.dropped_gestures
                .extend(gestures.map(|gesture| (id, gesture)));
        }
        self.leases.end_all(LeaseEnd::OtherProject);
        self.jobs.stop_where(now.running, |job| {
            let is_for_it =
                job.result == ResultIs::ForItsProject && job.versions.contains_key(PROJECT_INPUT);
            is_for_it.then_some(JobState::Outdated)
        });
        let (number, former) = self.stream.replace_project(project.clone());
        self.spent.leave(former);
        for client in self.clients.iter_mut() {
            if let Some(mailbox) = &mut client.mailbox {
                // Непрочитанное о прежних записях копией выбрасывается вместе с остальным: их называет сам разрыв.
                let renamings = self.stream.renamings_after(EventNumber(0));
                let former = mailbox.replace_project(project.clone(), number, renamings);
                self.spent.leave(former);
                client.bell.ring();
            }
        }
        self.forget_answers();
        // То, на что хватало прав в прежнем проекте, доживает с ними же.
        for standing in self.accounts.enter(project.clone(), self.now) {
            for client in self.clients.of(&standing) {
                self.announce_rights(client, Cause::kernel());
            }
        }
        // Работы остались, и их состояние подписчики узнают заново: прежние новости о них выброшены.
        self.settle_up();
        number
    }

    /// Открытый проект записали копией в другой файл, и имя у него теперь другое.
    pub fn rename_project(&mut self, from: ProjectId, to: ProjectId, cause: Cause, now: Now) {
        self.accounts.rename(to.clone());
        let body = EventBody::ProjectRenamed {
            project: to.clone(),
        };
        let at = self.publish(News::new(cause, body), now);
        self.stream.remember_renaming(Renaming { at, from, to });
    }

    /// Владелец отвечал о прежнем проекте. Номера веток повторяются, и согласие открыть одну открыло бы здесь другую. Вопросы, на которые
    /// он ещё не ответил, снимаются по той же причине.
    fn forget_answers(&mut self) {
        let closed = self.clients.iter_mut().flat_map(|client| {
            let (id, closed) = (client.id, client.questions.clear());
            closed.into_iter().map(move |closed| (closed, id))
        });
        let closed: Vec<_> = closed.collect();
        for (closed, client) in closed {
            self.announce_closed(closed, client, Cause::kernel());
        }
    }

    /// Ветку убрали. Кончается всё, что держалось на её документе: аренды, работы для неё и её показ. Права остаются: номер
    /// ветки второй раз не выдают, и открыть ими нечего.
    pub fn drop_variant(&mut self, variant: VariantId, now: Now) {
        let now = self.advance(now);
        self.leases.end_all_from(variant);
        self.stream.forget_playback(variant);
        self.jobs.stop_where(now.running, |job| {
            // Видео пишут по снимку, который у работы с собой: ветка ему больше не нужна, как и прежний проект.
            job.input.filter(|input| {
                input.variant == variant && job.result == ResultIs::ForItsProject
            })?;
            let refusal = Refusal::new(RefusalCode::NotFound).because(reasons::VARIANT_NOT_FOUND);
            Some(JobState::Failed {
                refusal: refusal.with("variant", variant.0),
            })
        });
        self.settle_up();
    }
}
