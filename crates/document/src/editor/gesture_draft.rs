//! Жест, который двигают в стороне от документа.
//!
//! Каждый кадр жеста исполняет команды, а чужая правка заставляет повторить их все. Под замком этому не место, поэтому жест
//! берут копией ([`EditorController::gesture_draft`]), двигают её снаружи и кладут обратно
//! ([`EditorController::put_gesture`]). Если жест тем временем подвинули другим путём, копия устарела и её берут заново.
//!
//! Версия документа могла за это время и смениться. Копия всё равно ложится: сделанное рукой не пропадает, а новую версию
//! жест догонит следующим делом ([`Chore`](super::Chore)).
use super::{
    Basis, CommandError, EditorCommand, EditorController,
    aside::Outdated,
    author::{Author, Signature},
    batch::Batch,
    controller::Entry,
    foreseen::{Foreseen, Saved},
    gesture::{GestureOutcome, GestureStamp, OpenGesture},
    history::Edge,
    outcome::{CommandOutcome, DocumentChange, DocumentRevision, Snapshots},
    publish::{Edited, tidy_after},
    rebase::Hand,
    versions::Records,
};
use crate::model::{
    difference::DocumentObject,
    knowledge::{Knowledge, KnowledgeRevision},
    project::{Place, Project},
};
use std::{collections::BTreeSet, ops::Range};

/// Копия открытого жеста и всё, на чём он лежит. Стоит нескольких указателей.
#[derive(Debug, Clone)]
pub struct GestureDraft {
    author: Author,
    gesture: OpenGesture,
    /// Сколько движений было у жеста, когда с него сняли копию.
    taken_at: u64,
    confirmed: Project,
    revision: DocumentRevision,
    knowledge: Knowledge,
    /// Правил ли документ после версии, на которой жест лежит, кто-то другой.
    is_foreign_under: bool,
    saved: Saved,
    edge: Edge,
}

/// Жест, каким его видел автор: подтверждённый документ, то, что было под рукой, и версия, на которой это лежало. Стоит
/// нескольких указателей.
#[derive(Debug, Clone)]
pub struct SeenGesture {
    confirmed: Project,
    shown: Project,
    revision: DocumentRevision,
}

/// Жест, готовый стать правкой: порядок наведён, правила документа проверены.
#[derive(Debug, Clone)]
pub struct FinishedGesture {
    author: Author,
    gesture: OpenGesture,
    taken_at: u64,
    revision: DocumentRevision,
    knowledge: KnowledgeRevision,
    before: Project,
    edited: Edited,
    foreseen: Foreseen,
}

impl FinishedGesture {
    /// Каким документ был и каким станет.
    pub const fn snapshots(&self) -> (&Project, &Project) {
        (&self.before, &self.edited.document)
    }

    pub const fn change(&self) -> &DocumentChange {
        &self.edited.change
    }
}

impl GestureDraft {
    pub const fn author(&self) -> Author {
        self.author
    }

    pub const fn place(&self) -> Place {
        self.gesture.place()
    }

    /// Какой жест и какой его кадр виден.
    pub const fn stamp(&self) -> GestureStamp {
        self.gesture.stamp()
    }

    /// Документ, каким он виден под рукой.
    pub const fn document(&self) -> &Project {
        self.gesture.shown()
    }

    /// Документ, от которого считают перетаскивание: кадр предпросмотра в него не входит.
    pub const fn base(&self) -> &Project {
        self.gesture.base()
    }

    /// Подтверждённый документ, поверх которого жест лежит.
    pub const fn confirmed(&self) -> &Project {
        &self.confirmed
    }

    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Почему жест снят. Пока рука не отпустила, причину получает каждая её правка.
    pub const fn lost(&self) -> Option<&CommandError> {
        self.gesture.lost()
    }

    /// Каким жест виден сейчас: по этому потом узнают, то же ли под рукой.
    pub fn seen(&self) -> SeenGesture {
        SeenGesture {
            confirmed: self.confirmed.clone(),
            shown: self.document().clone(),
            revision: self.revision,
        }
    }

    /// Всё ли под рукой осталось таким, каким его видел автор: жест делает то же самое, а его объектов с тех пор никто не
    /// трогал. Чужая правка рядом — не повод переспрашивать, иначе рядом с работающим человеком жест было бы не подтвердить
    /// никогда. Правка тех же объектов — повод, даже если вернули прежнее.
    pub fn is_as_seen(&self, seen: &SeenGesture, records: &Records) -> bool {
        // Кто что писал в забытых версиях, уже не узнать.
        if records.since() > seen.revision {
            return false;
        }
        let own = self.document().touched_since(&self.confirmed);
        if own != seen.shown.touched_since(&seen.confirmed) {
            return false;
        }
        let in_hand: BTreeSet<DocumentObject> = own.iter().map(|touched| touched.object).collect();
        let mut foreign = records.foreign(seen.revision, self.author);
        let is_overwritten = foreign.any(|version| {
            let mut written = version.claims().iter().filter(|one| one.hold.is_write());
            written.any(|claim| in_hand.contains(&claim.unit.object))
        });
        let difference = self.document().touched_since(&seen.shown);
        let looks_other = difference.iter().any(|one| in_hand.contains(&one.object));
        !is_overwritten && !looks_other
    }

    /// Повели ли его вообще.
    pub fn has_moved(&self) -> bool {
        self.gesture.has_moved()
    }

    /// Номера всего, что жест создал. Пока он не подтверждён, снаружи их не называют.
    pub fn numbers(&self) -> Vec<Range<u64>> {
        self.gesture.numbers()
    }

    /// Кладёт жест на нынешнюю версию документа, если он лежит на прежней.
    pub fn catch_up(&mut self) {
        if self.gesture.laid_on() == self.revision {
            return;
        }
        let confirmed = (&self.confirmed, self.revision);
        let hand = Hand {
            place: self.gesture.place(),
            knowledge: &self.knowledge,
        };
        if self.is_foreign_under {
            self.gesture.replay_on_foreign(confirmed, hand);
        } else {
            self.gesture.replay_on(confirmed, hand);
        }
    }

    /// Пересчитывает жест по нынешним ответам служб, даже если документ под ним прежний: под рукой годились и прошлые.
    pub fn recount(&mut self) {
        if self.gesture.laid_on() != self.revision {
            return self.catch_up();
        }
        let confirmed = (&self.confirmed, self.revision);
        let hand = Hand {
            place: self.gesture.place(),
            knowledge: &self.knowledge,
        };
        self.gesture.replay_on(confirmed, hand);
    }

    /// Что жест сделал с документом.
    pub fn change(&self) -> DocumentChange {
        self.gesture.clone().take_description()
    }

    /// Ответ на движение руки: что было видно до него и что теперь.
    pub fn outcome(&self, before: Project, change: DocumentChange) -> CommandOutcome {
        let after = self.document().clone();
        let snapshots = Snapshots { before, after };
        CommandOutcome::new(self.revision, self.place(), change, snapshots)
    }

    /// Команды жеста по порядку.
    pub fn commands(&self) -> Vec<EditorCommand> {
        self.gesture.commands().cloned().collect()
    }

    /// Правка той же руки: она остаётся в жесте, что бы ни показал следующий кадр.
    pub fn step(&mut self, command: EditorCommand) -> Result<DocumentChange, CommandError> {
        self.catch_up();
        let (gesture, hand) = self.hand();
        gesture.step(command, hand)
    }

    /// Новый кадр вместо прошлого. Пакет исполняют столько раз, сколько понадобится, поэтому собирать его надо по тому, что в
    /// нём, а не по памяти о прошлом разе.
    pub fn show<T, E: From<CommandError>>(
        &mut self,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<(DocumentChange, T), E> {
        self.catch_up();
        let (gesture, hand) = self.hand();
        gesture.preview_batch(commands, hand)
    }

    /// Под рукой некуда встать: монтаж показан таким, каким был до жеста.
    pub fn show_nothing(&mut self) {
        self.catch_up();
        self.gesture.preview_nothing();
    }

    fn hand(&mut self) -> (&mut OpenGesture, Hand<'_>) {
        let hand = Hand {
            place: self.gesture.place(),
            knowledge: &self.knowledge,
        };
        (&mut self.gesture, hand)
    }

    /// Есть ли на всё, что понадобилось жесту, окончательные ответы служб. Под рукой годятся и прошлые, а подтвердить по ним
    /// вправе только окно: человек видит, на что соглашается.
    pub fn check_answers(&self) -> Result<(), CommandError> {
        let basis = Basis::Final(&self.knowledge);
        let mut batch = Batch::over(&self.confirmed, self.place(), basis)?;
        for command in self.gesture.commands() {
            // Почему команда не прошла, скажет сам жест. Здесь важно, чего ей не хватило.
            if batch.take(command.clone()).is_err() {
                break;
            }
        }
        batch.unanswered().map_or(Ok(()), Err)
    }

    /// Готовит подтверждение: наводит порядок и сверяет документ с правилами. Отказ говорит, чем жест кончился вместо этого.
    pub fn finish(mut self) -> Result<FinishedGesture, GestureOutcome> {
        self.catch_up();
        if let Some(cause) = self.gesture.lost() {
            return Err(GestureOutcome::Lost(cause.clone()));
        }
        // Нажали и не повели, либо увели и вернули: отменять потом было бы нечего.
        if !self.gesture.has_moved() || *self.gesture.shown() == self.confirmed {
            return Err(GestureOutcome::NothingChanged);
        }
        // Номера созданного жест держал сам, поэтому повторять его незачем: занять могли только то, что возьмёт уборка.
        let mut document = self.gesture.shown().clone();
        let (place, knowledge) = (self.gesture.place(), &self.knowledge);
        tidy_after(&mut document, place, &self.confirmed, knowledge)
            .map_err(GestureOutcome::Lost)?;
        let foreseen = Foreseen {
            claims: None,
            measured: self.edge.measure(&self.confirmed, &document),
            is_saved: Some(self.saved.compare(&document)),
        };
        Ok(FinishedGesture {
            author: self.author,
            taken_at: self.taken_at,
            revision: self.revision,
            knowledge: self.knowledge.revision(),
            before: self.confirmed,
            edited: Edited {
                document,
                change: self.gesture.clone().take_description(),
            },
            foreseen,
            gesture: self.gesture,
        })
    }
}

impl EditorController {
    /// Копия открытого жеста этого автора. `None` — жеста нет.
    pub fn gesture_draft(&self, author: Author) -> Option<GestureDraft> {
        let gesture = self.gestures.get(&author)?;
        let laid_on = gesture.laid_on();
        Some(GestureDraft {
            author,
            taken_at: gesture.moves(),
            gesture: gesture.clone(),
            confirmed: self.confirmed.clone(),
            revision: self.revision,
            knowledge: self.knowledge.clone(),
            is_foreign_under: self.versions.has_foreign_after(laid_on, author),
            saved: self.savepoint.saved(),
            edge: self.history.edge(author),
        })
    }

    /// Жест, который ещё лежит на прежней версии.
    pub(super) fn gesture_behind(&self) -> Option<GestureDraft> {
        let mut gestures = self.gestures.iter();
        let behind = gestures.find(|(_, gesture)| gesture.laid_on() != self.revision);
        self.gesture_draft(*behind?.0)
    }

    /// Кладёт подвинутый жест на место и отдаёт метку того, что теперь видно. Отказ — его двигали и другим путём.
    pub fn put_gesture(&mut self, mut draft: GestureDraft) -> Result<GestureStamp, Outdated> {
        let open = self.gestures.get_mut(&draft.author);
        let still = open.filter(|open| open.is_still(&draft.gesture, draft.taken_at));
        let put = still.ok_or(Outdated).map(|open| {
            std::mem::swap(open, &mut draft.gesture);
            open.stamp()
        });
        self.leave(draft);
        put
    }

    /// Подтверждает жест: всё, что он сделал, становится одной записью истории. Чужие жесты и лишнее прошлое ждут, пока до
    /// них дойдут, см. [`Self::next_chore`].
    ///
    /// Отказ — пока жест готовили, его подвинули, вышла другая версия, пришли другие ответы или заняли номера.
    pub fn release_gesture(
        &mut self,
        mut finished: FinishedGesture,
        signature: &Signature,
    ) -> Result<CommandOutcome, Outdated> {
        let author = finished.author;
        let is_current = finished.revision == self.revision
            && finished.knowledge == self.knowledge.revision()
            && author == signature.author;
        let open = self.gestures.get(&author).filter(|_| is_current);
        let is_still = open.is_some_and(|open| open.is_still(&finished.gesture, finished.taken_at));
        if !is_still || finished.edited.document.confirm_numbers().is_err() {
            self.leave(finished);
            return Err(Outdated);
        }
        let FinishedGesture {
            gesture,
            edited,
            foreseen,
            before,
            ..
        } = finished;
        let place = gesture.place();
        let open = self.gestures.remove(&author);
        self.leave((open, gesture, before));
        let outcome = self.release_edited(signature, place, edited, Entry::Own, foreseen);
        // Жест — законченное действие: дальнейший набор текста начнёт свою запись.
        self.finish_typing_by(author);
        Ok(outcome)
    }
}
