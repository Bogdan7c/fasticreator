//! Повторы: одна операция применяется один раз, сколько бы раз её ни прислали.
use super::Hub;
use crate::{
    clients::Link,
    operations::{Operation, Recall, Reply},
    record,
    rights::{Need, Spending},
    time::Now,
};
use protocol::{Decision, Refusal};

impl Hub {
    /// Спрашивает, не было ли уже такой операции. Зовут дважды: до подготовки и под тем замком, где правка
    /// публикуется, — за время подготовки тот же повтор мог пройти соседним путём.
    ///
    /// `need` — право на само действие: прежний ответ не отдают тому, у кого это право с тех пор забрали.
    /// Оборванное подключение не помеха: правка, успевшая пройти, запомнится, и вернувшийся клиент получит
    /// прежний ответ.
    pub fn recall(
        &mut self,
        link: Link,
        need: &Need,
        operation: &Operation,
        now: Now,
    ) -> Result<Recall, Refusal> {
        let now = self.advance(now);
        let client = self.clients.known_mut(link)?;
        let limits = &self.limits.operations;
        let recalled = client.operations.recall(operation, now.running, limits);
        if matches!(recalled, Ok(Recall::New)) {
            return recalled;
        }
        record::repeated(link.client, &operation.id);
        let need = need.already_sent();
        let rights = &self.accounts.of(&client.standing).rights;
        let verdict = rights.judge(&need, now.unix_seconds, &Spending::default());
        if verdict.decision == Decision::Deny {
            let refusal = verdict.refusal(&need);
            self.note_refusal(need.cause(link.client), &refusal);
            return Err(refusal);
        }
        recalled
    }

    /// Запоминает ответ, в том же замке, где правка применена. Отказ «попробуй ещё раз» не запоминается:
    /// повтор и есть то, чего он просит.
    pub fn remember(&mut self, link: Link, operation: &Operation, reply: Reply, now: Now) {
        let now = self.advance(now);
        // Забытому клиенту отвечать некому: `recall` перед правкой уже отказал бы.
        if let Ok(client) = self.clients.known_mut(link) {
            let limits = &self.limits.operations;
            client
                .operations
                .remember(operation, reply, now.running, limits);
        }
    }
}
