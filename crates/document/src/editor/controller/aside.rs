//! Правка от версии, которую клиент видел: что берут под замком и что под ним выпускают.
use super::{EditorController, Entry};
use crate::editor::{
    aside::{Certainty, Outdated, Ready, Standpoint},
    author::{Author, Signature},
    foreseen::Foreseen,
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
        // Дальше чужие правки идут своим чередом, а эта нумерует созданное отсюда: по этому же месту потом отличают её
        // объекты от прежних.
        let mut current = self.confirmed.clone();
        current.begin_numbering();
        Some(Standpoint {
            author,
            expected: recalled.document,
            expected_revision: expected,
            current,
            revision: self.revision,
            records: recalled.records,
            knowledge: self.knowledge.clone(),
            certainty: Certainty::Final,
            saved: self.savepoint.saved(),
            edge: self.history.edge(author),
        })
    }

    /// Самая старая версия, которую ещё помнят: от более ранней не правят и не читают.
    pub const fn oldest_revision(&self) -> DocumentRevision {
        self.versions.since()
    }

    /// Последняя версия, которую выпустил этот автор.
    pub fn last_revision_of(&self, author: Author) -> Option<DocumentRevision> {
        self.versions.last_of(author)
    }

    /// Выпускает подготовленную правку. Она всегда своя запись истории, и жеста автора не касается: тот пересчитают поверх.
    ///
    /// Отказ — пока правку готовили, вышла другая версия, пришли другие ответы служб или заняли её номера. Готовят заново.
    pub fn publish(
        &mut self,
        ready: Ready,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        let released = self.release(ready, signature);
        self.finish_chores();
        released
    }

    /// То же, но чужие жесты и лишнее прошлое ждут, пока до них дойдут: [`Self::next_chore`]. Так выпускают под замком.
    pub fn release(
        &mut self,
        ready: Ready,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        self.release_as(ready, signature, Entry::Own)
    }

    /// Можно ли дописать к правке, которая выпустила версию `since`: она ли последняя, этого ли автора и не стоит ли особняком. Знает это сама запись.
    pub fn takes_more(&self, author: Author, since: DocumentRevision) -> bool {
        self.history.takes_more(author, since).is_some()
    }

    /// Дописывает правкой последнюю запись автора: отменяются они вместе. Годится, только пока после неё документ никто не
    /// менял; иначе это обычная новая запись.
    pub fn release_completing(
        &mut self,
        ready: Ready,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        self.finish_typing_by(signature.author);
        self.release_as(ready, signature, Entry::Last)
    }

    /// Выпускает новую версию, а записи в истории не оставляет: файл на диске переписал не автор, и его `Ctrl+Z` прежнего файла не вернёт. Отменённое им раньше повторить
    /// можно и после этого.
    pub fn release_beside_history(
        &mut self,
        ready: Ready,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        self.release_as(ready, signature, Entry::Nowhere)
    }

    fn release_as(
        &mut self,
        mut ready: Ready,
        signature: &Signature,
        entry: Entry,
    ) -> Result<CommandOutcome, Outdated> {
        // Условие 4: ответы те же, что при подготовке. Правке, которой они не понадобились, новые не мешают.
        let has_other_answers =
            ready.leans_on_answers && ready.knowledge != self.knowledge.revision();
        let is_current = ready.revision == self.revision && !has_other_answers;
        if !is_current || ready.prepared.claim_numbers().is_err() {
            self.leave(ready);
            return Err(Outdated);
        }
        let edited = ready.prepared.into_edited();
        let foreseen = Foreseen {
            claims: Some(ready.claims),
            ..ready.foreseen
        };
        Ok(self.release_edited(signature, ready.place, edited, entry, foreseen))
    }
}
