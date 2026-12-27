//! Живая правка под рукой. Пробу видит только её хозяин, а в документ и в историю уходит одна законченная правка.
//!
//! Жест двигают в стороне: под замком берут копию, снаружи исполняют команды, под замком кладут обратно. Номер пробы растёт,
//! поэтому опоздавшая свежую не затирает, а подтверждают ровно то, что клиент видел.
use super::{
    Session,
    lock::shielded,
    package::{Halt, Name, edit_right},
    sent::run_sent,
    state::{Hand, Inside, told},
    waiting::{Awaited, Wanted},
};
use crate::{
    clients::Link,
    events::{Cause, News},
    operations::{Fingerprint, Operation, Reply},
    reasons, record,
    rights::{Need, Permit},
    time::Now,
};
use document::{
    editor::{
        Author, CommandError, CommandOutcome, FinishedGesture, GestureDraft, GestureOutcome,
        GestureStamp, Operation as Named, Outdated, Signature,
    },
    model::project::Place,
};
use operations::{
    Account, PackageFault, Report, Unborn, fault_of_gesture, fault_of_waiting, label_of,
};
use protocol::{
    Command, EditMode, EventBody, GestureId, OperationId, Preview, Receipt, Refusal, RefusalCode,
};

/// Проба, которую ещё предстоит положить на место.
struct Shown {
    draft: GestureDraft,
    names: Account,
    preview: Preview,
}

impl Inside {
    fn begin_hand(
        &mut self,
        link: Link,
        gesture: GestureId,
        place: (&protocol::Place, Place),
        now: Now,
    ) -> Result<Preview, Refusal> {
        let author = self.author_of(link)?;
        let revision = self.revision();
        let same = self.hands.get(&author).filter(|hand| {
            let is_fresh = hand.number == 0 && hand.place == *place.0;
            is_fresh && hand.gesture == gesture && hand.client == link.client()
        });
        if same.is_some() {
            // Ответ на прошлую такую же просьбу не дошёл.
            return Ok(empty_preview(gesture, revision));
        }
        self.check_sound()?;
        let permit = self.hub.authorize(link, &edit_right(), now)?;
        if self.editor.gesture_stamp(author).is_some() {
            let busy = fault_of_gesture(document::editor::GestureError::AlreadyOpen);
            return Err(busy.into());
        }
        self.hub.begin_gesture(gesture, permit, now)?;
        let opened = self.editor.begin_gesture_by(author, place.1);
        let stamp = opened.map_err(|error| Refusal::from(fault_of_gesture(error)))?;
        let hand = Hand {
            client: link.client(),
            gesture,
            place: place.0.clone(),
            number: 0,
            shown: None,
            told: stamp,
            names: Account::default(),
        };
        self.hands.insert(author, hand);
        Ok(empty_preview(gesture, revision))
    }

    /// Кладёт пробу на место. `None` — жест за это время подвинули другим путём, и её готовят заново.
    fn put_shown(
        &mut self,
        link: Link,
        show: &Show<'_>,
        shown: Shown,
    ) -> Result<Option<Preview>, Refusal> {
        self.check_sound()?;
        let (_, hand) = self.hand_of(link, show.gesture)?;
        check_number(hand, show)?;
        let Ok(stamp) = self.editor.put_gesture(shown.draft) else {
            return Ok(None);
        };
        let (_, hand) = self.hand_of(link, show.gesture)?;
        hand.number = show.number;
        hand.shown = Some(show.fingerprint);
        hand.told = stamp;
        hand.names = shown.names;
        Ok(Some(shown.preview))
    }

    fn begin_commit(
        &mut self,
        commit: &Commit<'_>,
        now: Now,
    ) -> Result<Committing, Halt<GestureOutcome>> {
        let link = commit.link;
        let memo = commit.name.memo(self, None);
        self.recall(link, &edit_right(), memo.as_ref(), now)?;
        self.check_sound()?;
        let (author, hand) = self.hand_of(link, commit.gesture)?;
        if hand.number != commit.number {
            return Err(Halt::Refused(
                Refusal::new(RefusalCode::Conflict)
                    .because(reasons::GESTURE_OTHER_NUMBER)
                    .in_field("number")
                    .with("shown", hand.number),
            ));
        }
        let (seen, names) = (hand.told, hand.names.clone());
        Ok(Committing {
            author,
            seen,
            names,
            draft: self.draft_of(author)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
        })
    }

    /// Под рукой теперь другое: клиент сперва посмотрит. Отказ запоминают, иначе повтор той же просьбы подтвердил бы то,
    /// чего клиент так и не увидел.
    fn show_recounted(
        &mut self,
        commit: &Commit<'_>,
        draft: GestureDraft,
        preview: &Preview,
        now: Now,
    ) -> Result<Option<Refusal>, Refusal> {
        let (_, hand) = self.hand_of(commit.link, commit.gesture)?;
        let number = hand.number;
        let Ok(stamp) = self.editor.put_gesture(draft) else {
            return Ok(None);
        };
        let (_, hand) = self.hand_of(commit.link, commit.gesture)?;
        hand.told = stamp;
        let preview = serde_json::to_value(preview).unwrap_or_default();
        let refusal = Refusal::new(RefusalCode::Conflict)
            .because(reasons::GESTURE_RECOUNTED)
            .with("shown", number)
            .with("preview", preview);
        if let Name::Given(operation, _) = commit.name {
            let memo = commit.name.memo(self, None);
            self.refuse(commit.link, operation, memo.as_ref(), &refusal, now);
        }
        Ok(Some(refusal))
    }

    fn release_hand(
        &mut self,
        commit: &Commit<'_>,
        ready: Finished,
        permits: &[Permit],
        now: Now,
    ) -> Result<Result<(Receipt, CommandOutcome), Outdated>, Halt<GestureOutcome>> {
        let link = commit.link;
        let memo = commit.name.memo(self, None);
        self.recall(link, &edit_right(), memo.as_ref(), now)?;
        self.check_sound()?;
        self.check_world(ready.world)?;
        self.hub.confirm_all(permits, now)?;
        let (author, hand) = self.hand_of(link, commit.gesture)?;
        if hand.told != ready.seen {
            // Другим путём клиент уже показал новую пробу, и эта подтверждает не её.
            return Ok(Err(Outdated));
        }
        let operation = &ready.operation;
        let signature = Signature::named(author, Named::new(operation.as_str()));
        let outcome = match self.editor.release_gesture(ready.finished, &signature) {
            Ok(outcome) => outcome,
            Err(outdated) => return Ok(Err(outdated)),
        };
        self.close_hand(link, author);
        let revision = told(outcome.revision());
        let receipt = Receipt {
            operation: operation.clone(),
            revision,
            mode: EditMode::Apply,
            created: ready.report.created,
            touched: ready.report.touched.clone(),
            consequences: ready.report.consequences,
            repeated: false,
            gesture: Some(commit.gesture),
        };
        let cause = Cause::operation(link.client(), operation.clone());
        let body = EventBody::Edited {
            variant: super::MAIN,
            revision,
            label: ready.label,
            touched: ready.report.touched,
        };
        self.hub.publish(News::new(cause, body), now);
        record::applied(link.client(), operation, revision);
        self.keep_receipt(link, memo, &receipt, now);
        Ok(Ok((receipt, outcome)))
    }

    fn keep_receipt(&mut self, link: Link, memo: Option<Operation>, receipt: &Receipt, now: Now) {
        if let Some(memo) = memo {
            let reply = Reply::Receipt(Box::new(receipt.clone()));
            self.hub.remember(link, &memo, reply, now);
        }
    }

    /// Жест кончился ничем: вернули на место или так и не повели.
    fn end_empty(
        &mut self,
        commit: &Commit<'_>,
        operation: OperationId,
        now: Now,
    ) -> Result<Receipt, Refusal> {
        let (author, _) = self.hand_of(commit.link, commit.gesture)?;
        self.close_hand(commit.link, author);
        let receipt = Receipt {
            operation,
            revision: self.revision(),
            mode: EditMode::Apply,
            created: Vec::new(),
            touched: Vec::new(),
            consequences: Vec::new(),
            repeated: false,
            gesture: Some(commit.gesture),
        };
        let memo = commit.name.memo(self, None);
        self.keep_receipt(commit.link, memo, &receipt, now);
        Ok(receipt)
    }
}

/// Очередная проба.
pub(super) struct Show<'a> {
    pub gesture: GestureId,
    pub number: u64,
    pub commands: &'a [Command],
    pub fingerprint: Fingerprint,
}

/// Квитанция и сам итог. Итога нет, если жест кончился ничем: вернули на место или так и не повели.
pub(super) type Committed = (Receipt, Option<CommandOutcome>);

pub(super) struct Commit<'a> {
    pub link: Link,
    pub gesture: GestureId,
    /// Проба, которую клиент видел.
    pub number: u64,
    pub name: &'a Name,
}

struct Committing {
    author: Author,
    seen: GestureStamp,
    names: Account,
    draft: GestureDraft,
    world: u64,
    attempts: u32,
}

struct Finished {
    finished: FinishedGesture,
    seen: GestureStamp,
    operation: OperationId,
    report: Report,
    label: String,
    world: u64,
}

fn check_number(hand: &Hand, show: &Show<'_>) -> Result<(), Refusal> {
    if show.number > hand.number {
        return Ok(());
    }
    // Опоздавшая проба свежую не затирает: клиент её уже перерисовал.
    Err(Refusal::new(RefusalCode::Conflict)
        .because(reasons::GESTURE_LATE)
        .in_field("number")
        .with("shown", hand.number))
}

const fn empty_preview(gesture: GestureId, revision: protocol::Revision) -> Preview {
    Preview {
        gesture,
        number: 0,
        revision,
        created: Vec::new(),
        touched: Vec::new(),
        consequences: Vec::new(),
    }
}

/// Что под рукой стало другим. Созданное названо именами пробы.
fn preview_of(gesture: GestureId, number: u64, draft: &GestureDraft, names: &Account) -> Preview {
    let snapshots = (draft.confirmed(), draft.document());
    let report = names.report(snapshots, &draft.change(), super::MAIN);
    let Report {
        created,
        touched,
        consequences,
    } = Unborn::numbered(draft.numbers()).report(report);
    Preview {
        gesture,
        number,
        revision: told(draft.revision()),
        created,
        touched,
        consequences,
    }
}

impl Session {
    pub(super) fn begin_gesture_of(
        &self,
        link: Link,
        gesture: GestureId,
        place: &protocol::Place,
    ) -> Result<Preview, Refusal> {
        let address = super::reads::address(place)?;
        // Есть ли такое место, узнают снаружи: это обход документа.
        let (document, knowledge) = self.within(|inside, _| {
            let editor = &inside.editor;
            let document = editor.confirmed_document().clone();
            (document, editor.knowledge().clone())
        });
        shielded(|| document.seen_from(address, &knowledge).map(drop))?
            .map_err(|gone| Refusal::from(operations::fault_of_place(gone)))?;
        self.within(|inside, now| inside.begin_hand(link, gesture, (place, address), now))
    }

    pub(super) fn show_gesture(&self, link: Link, show: &Show<'_>) -> Result<Preview, Refusal> {
        let mut needs = self.needs_of_commands(show.commands)?;
        // Право на саму правку клиент получил, когда нажал: из-за каждой пробы владельца заново не спрашивают.
        needs.retain(|need| *need != edit_right());
        let (attempts, repeated) = self.within(|inside, now| {
            inside.check_sound()?;
            let (author, hand) = inside.hand_of(link, show.gesture)?;
            let is_same = hand.number == show.number && hand.shown == Some(show.fingerprint);
            if !is_same {
                check_number(hand, show)?;
            }
            let names = hand.names.clone();
            // Прав проба не тратит: спросят их, когда жест подтвердят.
            inside.hub.foresee_all(link, &needs, now)?;
            let repeated = is_same.then(|| inside.draft_of(author)).transpose()?;
            Ok::<_, Refusal>((
                inside.limits.attempts.get(),
                repeated.map(|draft| (draft, names)),
            ))
        })?;
        if let Some((draft, names)) = repeated {
            return shielded(|| preview_of(show.gesture, show.number, &draft, &names));
        }
        for _ in 0..attempts {
            let mut draft = self.within(|inside, _| {
                let (author, _) = inside.hand_of(link, show.gesture)?;
                inside.draft_of(author)
            })?;
            // Отказ может назвать и то, что жест уже держит, и то, что эта проба только собиралась создать.
            let unborn = Unborn::numbered(draft.numbers()).and_beyond(draft.confirmed());
            let shown = shielded(|| {
                let done = draft.show(|batch| run_sent(batch, show.commands));
                let (_, names) = done.map_err(|faulty| {
                    let refusal = Refusal::from(faulty.fault.of(show.commands));
                    refusal_of_lost(&draft).unwrap_or_else(|| unborn.refusal(refusal))
                })?;
                let preview = preview_of(show.gesture, show.number, &draft, &names);
                Ok::<_, Refusal>(Shown {
                    draft,
                    names,
                    preview,
                })
            })??;
            let put = self.within(|inside, _| inside.put_shown(link, show, shown))?;
            if let Some(preview) = put {
                return Ok(preview);
            }
        }
        Err(moves_on(attempts))
    }

    /// Подтверждает жест чужого клиента: ту пробу, которую он видел, и по окончательным ответам служб.
    pub(super) fn commit_hand(
        &self,
        commit: &Commit<'_>,
    ) -> Result<Committed, Halt<GestureOutcome>> {
        let mut begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        let (operation, permits) = self.permit_commit(commit, &begun.draft)?;
        for _ in 0..begun.attempts {
            let mut draft = begun.draft.clone();
            // Под рукой годились и прошлые ответы служб, а в документ идут только окончательные.
            shielded(|| draft.recount())?;
            if draft.lost().is_none() && draft.stamp() != begun.seen {
                let preview =
                    shielded(|| preview_of(commit.gesture, commit.number, &draft, &begun.names))?;
                let refusal =
                    self.within(|inside, now| inside.show_recounted(commit, draft, &preview, now))?;
                if let Some(refusal) = refusal {
                    return Err(Halt::Told(refusal));
                }
            } else {
                self.check_answers(commit, &operation, &draft)?;
                if let Some(done) = self.finish(commit, &begun, draft, &operation, &permits)? {
                    return Ok(done);
                }
            }
            begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        }
        Err(Halt::Refused(moves_on(begun.attempts)))
    }

    /// Подтверждает жест окна таким, каким он ложится сейчас: человек отпустил мышь, и второй раз он её не отпустит.
    pub(super) fn commit_as_shown(
        &self,
        commit: &Commit<'_>,
    ) -> Result<Committed, Halt<GestureOutcome>> {
        let mut begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        let (operation, permits) = self.permit_commit(commit, &begun.draft)?;
        for _ in 0..begun.attempts {
            let draft = begun.draft.clone();
            if let Some(done) = self.finish(commit, &begun, draft, &operation, &permits)? {
                return Ok(done);
            }
            begun = self.within(|inside, now| inside.begin_commit(commit, now))?;
        }
        Err(Halt::Refused(moves_on(begun.attempts)))
    }

    /// Права на всё, что в жесте. Право на саму правку клиент получил, когда его начинал, а чего требуют команды, пробы только
    /// примеряли: это спрашивают сейчас.
    fn permit_commit(
        &self,
        commit: &Commit<'_>,
        draft: &GestureDraft,
    ) -> Result<(OperationId, Vec<Permit>), Halt<GestureOutcome>> {
        let needs = self.needs_of_commands(&operations::record(&draft.commands()))?;
        self.within(|inside, now| {
            let operation = match commit.name {
                Name::Given(id, _) => id.clone(),
                Name::Unnamed => inside.name_an_operation()?,
            };
            let held = inside.hub.permit_of_gesture(commit.link, commit.gesture);
            let held = held.cloned();
            let needs = needs.into_iter();
            let needs = needs.filter(|need| held.is_none() || *need != edit_right());
            let needs = needs.map(|need| need.for_operation(operation.clone()));
            let needs: Vec<Need> = needs.collect();
            let permits = inside.hub.authorize_all(commit.link, &needs, now);
            let mut permits = permits.map_err(Halt::Told)?;
            permits.extend(held);
            Ok((operation, permits))
        })
    }

    /// Последний шаг: навести порядок и выпустить. `None` — документ успел уйти вперёд.
    fn finish(
        &self,
        commit: &Commit<'_>,
        begun: &Committing,
        draft: GestureDraft,
        operation: &OperationId,
        permits: &[Permit],
    ) -> Result<Option<Committed>, Halt<GestureOutcome>> {
        let label = label_of(&draft.commands());
        let finished = shielded(|| {
            let finished = draft.finish()?;
            let report = begun
                .names
                .report(finished.snapshots(), finished.change(), super::MAIN);
            Ok::<_, GestureOutcome>((finished, report))
        })?;
        let (finished, report) = match finished {
            Ok(finished) => finished,
            Err(GestureOutcome::Lost(cause)) => {
                self.within(|inside, _| inside.close_hand(commit.link, begun.author));
                return Err(Halt::Failed(Box::new(GestureOutcome::Lost(cause))));
            }
            Err(_) => {
                let receipt =
                    self.within(|inside, now| inside.end_empty(commit, operation.clone(), now))?;
                return Ok(Some((receipt, None)));
            }
        };
        let ready = Finished {
            finished,
            seen: begun.seen,
            operation: operation.clone(),
            report,
            label,
            world: begun.world,
        };
        let released =
            self.within(|inside, now| inside.release_hand(commit, ready, permits, now))?;
        Ok(released.ok().map(|(receipt, outcome)| {
            self.tidy();
            (receipt, Some(outcome))
        }))
    }

    fn check_answers(
        &self,
        commit: &Commit<'_>,
        operation: &OperationId,
        draft: &GestureDraft,
    ) -> Result<(), Halt<GestureOutcome>> {
        let Err(cause) = shielded(|| draft.check_answers())? else {
            return Ok(());
        };
        let CommandError::NotReady(questions) = cause else {
            // Почему жест не ложится, скажет он сам, когда его закончат.
            return Ok(());
        };
        let refusal = Refusal::from(fault_of_waiting(&questions));
        let wanted = Wanted::Gesture(commit.gesture);
        let awaited = Awaited::new(commit.link, operation, wanted, questions);
        let told = self.close_refused(commit.link, commit.name, None, refusal, awaited);
        Err(Halt::Told(told))
    }

    pub(super) fn cancel_hand(&self, link: Link, gesture: GestureId) -> Result<(), Refusal> {
        self.within(|inside, _| {
            let (author, _) = inside.hand_of(link, gesture)?;
            inside.close_hand(link, author);
            Ok(())
        })
    }
}

/// Почему жест снят, хотя рука его ещё держит.
fn refusal_of_lost(draft: &GestureDraft) -> Option<Refusal> {
    draft.lost().cloned().map(lost)
}

/// Чужая правка убрала то, что жест правил, или вместе с ним документ стал бы неверным.
pub(super) fn lost(cause: CommandError) -> Refusal {
    let why = Refusal::from(PackageFault::from(cause));
    let reason = why.reason.clone();
    let refusal = Refusal {
        code: RefusalCode::Conflict,
        ..why
    };
    let refusal = refusal.because(reasons::GESTURE_LOST);
    match reason {
        Some(reason) => refusal.with("why", String::from(reason)),
        None => refusal,
    }
}

fn moves_on(attempts: u32) -> Refusal {
    Refusal::new(RefusalCode::Busy)
        .because(reasons::DOCUMENT_MOVES_ON)
        .with("attempts", attempts)
}
