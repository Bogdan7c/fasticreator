//! Правка от версии, которую клиент видел: что берут под замком и что под ним выпускают.
use super::{EditorController, Entry};
use crate::editor::{
    aside::{Outdated, Ready, Standpoint},
    author::{Author, Signature},
    outcome::{CommandOutcome, DocumentRevision},
    versions::Records,
};

impl EditorController {
    /// Записи последних версий: кто и что писал последним. Спрашивать их можно вне замка.
    pub fn records(&self) -> Records {
        self.versions.records()
    }

    /// Всё, что нужно, чтобы подготовить правку вне замка от версии `expected`. `None` — такой версии уже не помнят:
    /// документ надо перечитать.
    pub fn standpoint(&self, author: Author, expected: DocumentRevision) -> Option<Standpoint> {
        let recalled = self.versions.recall(expected)?;
        Some(Standpoint {
            author,
            expected: recalled.document,
            expected_revision: expected,
            current: self.confirmed.clone(),
            revision: self.revision,
            records: recalled.records,
            knowledge: self.knowledge.clone(),
        })
    }

    /// Выпускает подготовленную правку. Она всегда своя запись истории, и жеста автора не касается: тот пересчитают поверх.
    ///
    /// Отказ — пока правку готовили, вышла другая версия, пришли другие ответы служб или заняли её номера. Готовят заново.
    pub fn publish(
        &mut self,
        ready: Ready,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        // Условие 4: ответы те же, что при подготовке. Правке, которой они не понадобились, новые не мешают.
        let has_other_answers =
            ready.leans_on_answers && ready.knowledge != self.knowledge.revision();
        if ready.revision != self.revision || has_other_answers {
            return Err(Outdated);
        }
        let edited = ready.prepared.confirm()?;
        let claims = Some(ready.claims);
        Ok(self.confirm(signature, ready.place, edited, Entry::Own, claims))
    }
}
