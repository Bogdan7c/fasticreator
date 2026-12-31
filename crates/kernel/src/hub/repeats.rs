//! Повторы: одна операция применяется один раз, сколько бы раз её ни прислали.
use super::Hub;
use crate::{
    clients::Link,
    detail::seen_within,
    operations::{Former, Kept, Moment, Operation, Recall, Reply},
    record,
    rights::Effective,
    rights::Spending,
    time::Now,
};
use protocol::{Decision, Refusal};

impl Hub {
    /// Спрашивает, не было ли уже такой операции. Зовут дважды: до подготовки и под тем замком, где правка
    /// публикуется, — за время подготовки тот же повтор мог пройти соседним путём.
    ///
    /// Прежний ответ не отдают тому, у кого забрали хоть одно из прав, на которых тот держится ([`Kept::on`]), а значений,
    /// которых клиенту больше не видно, в нём нет. Оборванное подключение не помеха: правка, успевшая пройти, запомнится, и
    /// вернувшийся клиент получит прежний ответ.
    pub fn recall(
        &mut self,
        link: Link,
        operation: &Operation,
        now: Now,
    ) -> Result<Recall, Refusal> {
        let now = self.advance(now);
        let client = self.clients.known_mut(link)?;
        let limits = &self.limits.operations;
        let gone = client.operations.forget_old(now.running, limits);
        self.spent.leave_all(gone);
        let rights = self.accounts.of(&client.standing);
        let rights = Effective {
            rights: &rights.rights,
            personal: &client.personal,
        };
        let recalled = client.operations.recall(operation);
        if !matches!(recalled, Ok(None)) {
            record::repeated(link.client, &operation.id);
        }
        let Some(Former {
            reply,
            needs,
            shown,
        }) = recalled?
        else {
            return Ok(Recall::New);
        };
        let denied = needs.iter().find_map(|need| {
            let need = need.already_sent().for_operation(operation.id.clone());
            let verdict = rights.judge(&need, now.unix_seconds, &Spending::default());
            let is_denied = verdict.decision == Decision::Deny;
            is_denied.then(|| (verdict.refusal(&need), need))
        });
        if let Some((refusal, need)) = denied {
            self.note_refusal(need.cause(link.client), &(&refusal).into());
            return Err(refusal);
        }
        let reply = match reply {
            Reply::Refused(refusal) => {
                let eyes = client.eyes(rights, now);
                let seen = seen_within(refusal, shown, |variant| eyes.detail(variant));
                Reply::Refused(seen)
            }
            other => other.clone(),
        };
        Ok(Recall::Repeated(reply))
    }

    /// Запоминает ответ, в том же замке, где правка применена. Отказ «попробуй ещё раз» не запоминается:
    /// повтор и есть то, чего он просит, и согласие владельца «один раз» на него сохраняется. Под одним ключом остаётся
    /// первый ответ.
    pub fn remember(&mut self, link: Link, operation: &Operation, kept: impl Into<Kept>, now: Now) {
        let now = self.advance(now);
        let moment = Moment {
            now: now.running,
            event: self.stream.last(),
        };
        let kept = kept.into();
        // Забытому клиенту отвечать некому: `recall` перед правкой уже отказал бы.
        let spent = match self.clients.known_mut(link) {
            Ok(client) => {
                if kept.asks_to_retry() {
                    client.questions.give_back(&operation.id);
                } else {
                    client.questions.settle(&operation.id);
                }
                let limits = &self.limits.operations;
                client.operations.remember(operation, kept, moment, limits)
            }
            Err(_) => vec![kept],
        };
        self.spent.leave_all(spent);
    }
}
