//! Другой проект под теми же клиентами.
use super::Hub;
use crate::{leases::LeaseEnd, time::Now};
use protocol::{EventNumber, ProjectId};

impl Hub {
    /// Открыт другой проект. Подключения, права и работы остаются, а всё, что держалось на прежнем документе, кончается:
    /// жесты, аренды, показ и непрочитанные новости. Каждый подписчик узнаёт об этом разрывом с именем нового проекта.
    ///
    /// У перемены свой номер события: иначе вернувшийся клиент, который прочитал всё до неё, ничего бы не заметил.
    pub fn replace_project(&mut self, project: &ProjectId, now: Now) -> EventNumber {
        self.advance(now);
        for client in self.clients.iter_mut() {
            let id = client.id;
            let gestures = std::mem::take(&mut client.gestures).into_keys();
            self.dropped_gestures
                .extend(gestures.map(|gesture| (id, gesture)));
        }
        self.leases.end_all(LeaseEnd::OtherProject);
        let (number, former) = self.stream.replace_project(project.clone());
        self.spent.leave(former);
        for client in self.clients.iter_mut() {
            if let Some(mailbox) = &mut client.mailbox {
                let former = mailbox.replace_project(project.clone(), number);
                self.spent.leave(former);
                client.bell.ring();
            }
        }
        // Работы остались, и их состояние подписчики узнают заново: прежние новости о них выброшены.
        self.settle_up();
        number
    }
}
