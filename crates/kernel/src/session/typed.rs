//! Вход для кода внутри программы: окна и помощников. Перевода в текст нет, а путь у правки тот же, что у чужого клиента:
//! права, записи, события, журнал и повторы.
use super::{
    Session,
    commits::{Commit, Trust},
    disputes::refusal_of,
    hands::{Hand, HandKind, NewHand, Told},
    history::{Disputed, Seeing, Turn},
    lock::shielded,
    package::{
        Carried, Case, Closing, Entry, Halt, Means, Order, Since, Unready, moves_on,
        report_by_snapshots,
    },
    sent::{mismatch, of_hand, questions_of},
    state::{Inside, Where, told},
    waiting::{Awaited, Wanted},
};
use crate::{
    clients::Link,
    operations::{BasedOn, Fingerprint, Reply},
    reasons,
    rights::{Deed, Permit},
    time::Now,
};
use document::{
    editor::{
        Author, Batch, CommandError, CommandOutcome, Conflict, Direction, DocumentChange,
        DocumentRevision, EditorCommand, GestureDraft, GestureOutcome, GestureStamp,
        HistoryOutcome, Unprepared,
    },
    model::{dispute::Unit, project::Place},
};
use operations::{PackageFault, Unborn};
use protocol::{EditMode, OperationId, Receipt, Refusal, RefusalCode, VariantId};
use std::sync::Arc;

/// Правка своими типами.
#[derive(Clone, Debug, Default)]
pub struct Package {
    /// `None` — та, которую клиент показывает, когда правит.
    variant: Option<VariantId>,
    place: Place,
    seen: Option<DocumentRevision>,
    reads: Vec<Unit>,
    completes: Option<DocumentRevision>,
}

impl Package {
    pub fn at(place: Place) -> Self {
        Self {
            place,
            ..Self::default()
        }
    }

    /// Правит эту ветку, какую бы клиент сейчас ни показывал: ответ службы относится к той, по которой её спросили.
    #[must_use]
    pub fn in_variant(mut self, variant: VariantId) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Решение принимали по этой версии. Не названа — по нынешней: чужих правок между ними не ищут.
    #[must_use]
    pub fn seen_at(mut self, revision: DocumentRevision) -> Self {
        self.seen = Some(revision);
        self
    }

    /// На чём решение построено, хотя сама правка этого не трогает.
    #[must_use]
    pub fn relying_on(mut self, reads: Vec<Unit>) -> Self {
        self.reads = reads;
        self
    }

    /// Доделывает правку, которая выпустила версию `since`: отмена вернёт сразу к началу той. Успел вмешаться кто-то ещё —
    /// это обычная новая правка.
    #[must_use]
    pub fn completing(mut self, since: DocumentRevision) -> Self {
        self.completes = Some(since);
        self
    }
}

/// Ключ повтора у правки своего кода.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnceKey {
    pub operation: OperationId,
    /// Отличает повтор от другой правки под тем же ключом.
    pub fingerprint: Fingerprint,
    /// Версия, которую код видел, когда решил править. Ответы хранятся ограниченно, и поздний повтор отличают по ней от новой
    /// просьбы. Споров она не заводит: для этого есть [`Package::seen_at`].
    pub seen: DocumentRevision,
}

/// Почему правка не прошла.
#[derive(Debug)]
pub enum Refused<E = CommandError> {
    /// Не пустило ядро: нет права, документ не поспеть догнать, открыт другой проект, чужой код упал.
    ByKernel(Box<Refusal>),
    /// Не выполнилась сама команда.
    ByDocument(E),
    /// Задела бы чужую работу.
    Conflict(Box<Conflict>),
}

impl<E> From<Refusal> for Refused<E> {
    fn from(refusal: Refusal) -> Self {
        Self::ByKernel(Box::new(refusal))
    }
}

/// Операция, у которой есть ключ повтора.
#[derive(Debug)]
pub enum Once<T> {
    Done(CommandOutcome, T),
    /// Она уже выполнена раньше. Вот что ядро о ней помнит.
    Before(Arc<Receipt>),
}

/// Почему пакет своего кода не прошёл: его собственный отказ и, если споткнулась команда, её отказ словами документа. Первый
/// уходит вызвавшему, а по второму ядро отвечает и помнит так же, как чужому клиенту.
struct Stumble<E> {
    own: E,
    cause: Option<CommandError>,
}

impl<E: From<CommandError>> From<CommandError> for Stumble<E> {
    fn from(cause: CommandError) -> Self {
        Self {
            own: cause.clone().into(),
            cause: Some(cause),
        }
    }
}

/// Кадр жеста.
#[derive(Clone, Debug)]
pub struct Frame<T = ()> {
    /// Что было видно до него и что теперь.
    pub outcome: CommandOutcome,
    pub stamp: GestureStamp,
    pub told: T,
}

impl Session {
    /// Команда человека. Пока в этом же месте открыт его жест, она входит в жест, иначе это своя запись истории.
    pub fn apply(
        &self,
        link: Link,
        place: Place,
        command: EditorCommand,
    ) -> Result<CommandOutcome, Refused> {
        let is_in_hand = self.within(|inside, _| {
            let variant = inside.variant_at(link, Where::Chosen)?;
            let hand = inside.open_hand(link)?;
            let is_here = |hand: &Hand| hand.variant == variant && hand.place == place;
            Ok::<_, Refusal>(hand.is_some_and(|(_, hand)| is_here(hand)))
        })?;
        if is_in_hand {
            return self.step_in_hand(link, command);
        }
        self.run(link, &Package::at(place), |batch| {
            batch.take(command.clone()).map(drop)
        })
        .map(|(outcome, ())| outcome)
    }

    /// Пакет команд, который сразу становится своей записью истории, что бы ни делала рука: файл разобрался, служба
    /// ответила. `commands` зовут не один раз, поэтому собирать пакет надо по тому, что в нём.
    ///
    /// Файл команда вправе назвать только настоящим путём ([`RealPath`](crate::RealPath)): подставить его в чужие команды
    /// сессии некуда, а по ссылке потом открыли бы не то, на что дали право.
    pub fn run<T, E: From<CommandError>>(
        &self,
        link: Link,
        package: &Package,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<(CommandOutcome, T), Refused<E>> {
        let case = Case::unnamed(link, self.name_an_operation()?, own_edit());
        match self.run_case(case, package, commands)? {
            Once::Done(outcome, told) => Ok((outcome, told)),
            // Повторов у безымянной не бывает.
            Once::Before(_) => Err(unexpected().into()),
        }
    }

    /// То же под ключом повтора: сколько раз её ни пришли, применится она однажды.
    pub fn run_once<T, E: From<CommandError>>(
        &self,
        link: Link,
        key: &OnceKey,
        package: &Package,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<Once<T>, Refused<E>> {
        let place = package.variant.map_or(Where::Chosen, Where::Named);
        let variant = self.within(|inside, _| inside.variant_at(link, place))?;
        let package = &package.clone().in_variant(variant);
        let based_on = Since::Seen(BasedOn::Revision(variant, told(key.seen)));
        let case = Case::sent(link, &key.operation, key.fingerprint, based_on, own_edit());
        self.run_case(case, package, commands)
    }

    fn run_case<T, E: From<CommandError>>(
        &self,
        case: Case,
        package: &Package,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<Once<T>, Refused<E>> {
        let completes = package.completes.map(|since| Entry::Completes(told(since)));
        let order = Order {
            case,
            variant: package.variant.map_or(Where::Chosen, Where::Named),
            place: package.place,
            expected: package.seen.map(told),
            mode: EditMode::Apply,
            means: Means::OwnCode,
            entry: completes.unwrap_or(Entry::Own),
            label: None,
        };
        let done = self.carry_out(
            &order,
            |_| Ok(package.reads.clone()),
            |batch| {
                commands(batch).map_err(|own| {
                    let cause = batch.stumbled().map(|(_, cause)| cause.clone());
                    Stumble {
                        cause: cause.or_else(|| batch.unanswered()),
                        own,
                    }
                })
            },
            |stand, ready, _, variant| {
                report_by_snapshots(stand.current(), ready.document(), variant)
            },
        );
        match done {
            Ok(Carried {
                outcome: Some(outcome),
                told,
                ..
            }) => Ok(Once::Done(outcome, told)),
            Ok(_) => Err(unexpected().into()),
            Err(halt) => self.refused(&order.case, halt),
        }
    }

    fn refused<T, E>(
        &self,
        case: &Case,
        halt: Halt<Unready<Stumble<E>>>,
    ) -> Result<Once<T>, Refused<E>> {
        let unready = match halt {
            Halt::Failed(unready) => *unready,
            Halt::Repeated(reply) => return repeated(reply),
            Halt::Told(refusal) => return Err(refusal.into()),
            Halt::Refused(told) => {
                let closed = self.close(case, Closing::on(Vec::new(), told));
                return closed.map_or_else(repeated, |refusal| {
                    Err(Arc::unwrap_or_clone(refusal).into())
                });
            }
        };
        let Unready {
            why,
            place,
            sight,
            unborn,
            needs,
            ran,
        } = unready;
        let (closing, refused) = match why {
            Unprepared::Refused(Stumble { own, cause }) => {
                let refusal = refusal_of_own(cause.clone(), &ran, &unborn);
                let wanted = Wanted::Own {
                    place,
                    commands: ran,
                };
                let closing = Closing {
                    awaited: Awaited::new(
                        case,
                        sight.variant,
                        wanted,
                        questions_of(cause.as_ref()),
                    ),
                    ..Closing::on(needs, refusal)
                };
                (closing, Refused::ByDocument(own))
            }
            Unprepared::Conflict(conflict) | Unprepared::Overtaken { conflict, .. } => {
                let closing = Closing::on(needs, refusal_of(&conflict, &sight));
                (closing, Refused::Conflict(conflict))
            }
        };
        // Та же просьба успела пройти соседним путём: ответ у них один.
        self.close(case, closing)
            .map_or_else(repeated, |_| Err(refused))
    }

    pub fn undo(&self, link: Link) -> Result<HistoryOutcome, Refusal> {
        self.step_through_history(link, Direction::Back)
    }

    pub fn redo(&self, link: Link) -> Result<HistoryOutcome, Refusal> {
        self.step_through_history(link, Direction::Forward)
    }

    fn step_through_history(
        &self,
        link: Link,
        direction: Direction,
    ) -> Result<HistoryOutcome, Refusal> {
        let turn = Turn {
            case: Case::unnamed(link, self.name_an_operation()?, Deed::new("history", &())),
            variant: Where::Chosen,
            expected: None,
            direction,
            seeing: Seeing::WholeDocument,
        };
        let mut disputed = None;
        let done = match self.turn(&turn) {
            // Нажать «отменить», когда отменять нечего, — не ошибка и не новость.
            Err(Halt::Refused(told))
                if told.refusal.reason.as_deref() == Some(reasons::HISTORY_ENDED) =>
            {
                return Ok(HistoryOutcome::NothingToDo);
            }
            done => done,
        };
        let done = self.conclude(&turn.case, done, |failed| {
            let Disputed {
                conflict,
                sight,
                needs,
            } = failed;
            let closing = Closing::on(needs, refusal_of(&conflict, &sight));
            disputed = Some(conflict);
            closing
        });
        match (done, disputed) {
            (_, Some(conflict)) => Ok(HistoryOutcome::Disputed(conflict)),
            (Ok(Carried { outcome, .. }), None) => {
                outcome.map(HistoryOutcome::Restored).ok_or_else(unexpected)
            }
            (Err(reply), None) => Err(refusal_in(reply)),
        }
    }

    /// Дальнейший набор текста начнёт свою запись истории.
    pub fn finish_typing(&self, link: Link) -> Result<(), Refusal> {
        self.within(|inside, _| {
            let author = inside.author_of(link)?;
            for (_, branch) in inside.branches.each_mut() {
                branch.editor.finish_typing_by(author);
            }
            Ok(())
        })
    }

    /// Нажали: дальше документ меняется под рукой, а история ждёт, чем кончится.
    pub fn begin_gesture(&self, link: Link, place: Place) -> Result<GestureStamp, Refusal> {
        self.within(|inside, now| inside.begin_own_hand(link, place, now))
    }

    /// Кадр под рукой вместо прошлого.
    pub fn preview<T, E: From<CommandError>>(
        &self,
        link: Link,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<Frame<T>, Refused<E>> {
        self.move_hand(link, |draft| draft.show(&commands))
    }

    /// Под рукой некуда встать: монтаж показан таким, каким был до жеста.
    pub fn preview_nothing(&self, link: Link) -> Result<Frame, Refused> {
        self.move_hand(link, |draft| {
            draft.show_nothing();
            Ok((DocumentChange::Unchanged, ()))
        })
    }

    fn step_in_hand(&self, link: Link, command: EditorCommand) -> Result<CommandOutcome, Refused> {
        let frame = self.move_hand(link, |draft| {
            let change = draft.step(command.clone())?;
            Ok::<_, CommandError>((change, ()))
        })?;
        Ok(frame.outcome)
    }

    fn move_hand<T, E: From<CommandError>>(
        &self,
        link: Link,
        mut shift: impl FnMut(&mut GestureDraft) -> Result<(DocumentChange, T), E>,
    ) -> Result<Frame<T>, Refused<E>> {
        let attempts = self.within(|inside, _| inside.limits.attempts.get());
        for _ in 0..attempts {
            let draft = self.within(|inside, _| {
                inside.check_sound()?;
                let author = inside.open_hand(link)?.map(|(author, _)| author);
                author.map(|author| inside.draft_of(author)).transpose()
            })?;
            let Some(mut draft) = draft else {
                return Err(Refused::ByDocument(CommandError::NoGesture.into()));
            };
            let moved = shielded(|| {
                draft.catch_up();
                let before = draft.document().clone();
                let done = shift(&mut draft);
                (before, done)
            })?;
            let (before, done) = moved;
            let (change, told) = done.map_err(Refused::ByDocument)?;
            let outcome = draft.outcome(before, change);
            let shown = (draft.author(), Told::of(&draft));
            let put = self.within(|inside, _| inside.put_own(link, draft, shown))?;
            if let Some(stamp) = put {
                return Ok(Frame {
                    outcome,
                    stamp,
                    told,
                });
            }
        }
        Err(moves_on(attempts).into())
    }

    /// Отпустили: весь жест становится одной записью истории.
    pub fn commit_gesture(&self, link: Link) -> Result<GestureOutcome, Refusal> {
        let (hand, is_owner) = self.within(|inside, _| {
            let hand = inside.open_hand(link)?;
            let hand = hand.map(|(_, hand)| (hand.gesture, hand.number));
            Ok::<_, Refusal>((hand, inside.is_owner(link)))
        })?;
        let Some((gesture, number)) = hand else {
            return Ok(GestureOutcome::AlreadyClosed);
        };
        let commit = Commit {
            case: Case::unnamed(link, self.name_an_operation()?, of_hand(gesture)),
            gesture,
            number,
            // Человек видит то, что подтверждает, и отпускает мышь один раз. Помощник на картинку не смотрит: у него спросят и
            // окончательные ответы служб, и ту ли пробу он подтверждает.
            trust: if is_owner {
                Trust::WhatIsShown
            } else {
                Trust::WhatWasSeen
            },
        };
        let mut lost = None;
        let done = self.commit_hand(&commit);
        let done = self.conclude(&commit.case, done, |outcome| {
            let refusal = match &outcome {
                GestureOutcome::Lost(cause) => super::hands::lost(cause.clone()),
                _ => unexpected(),
            };
            lost = Some(outcome);
            Closing::on(Vec::new(), refusal)
        });
        match (done, lost) {
            (_, Some(outcome)) => Ok(outcome),
            (Ok((_, outcome)), None) => {
                Ok(outcome.map_or(GestureOutcome::NothingChanged, GestureOutcome::Committed))
            }
            (Err(reply), None) => Err(refusal_in(reply)),
        }
    }

    pub fn cancel_gesture(&self, link: Link) -> Result<GestureOutcome, Refusal> {
        self.within(|inside, _| {
            let Some((author, _)) = inside.open_hand(link)? else {
                return Ok(GestureOutcome::AlreadyClosed);
            };
            let has_moved = inside.draft_of(author)?.has_moved();
            inside.drop_hand(author);
            Ok(if has_moved {
                GestureOutcome::Cancelled
            } else {
                GestureOutcome::NothingChanged
            })
        })
    }
}

impl Inside {
    fn begin_own_hand(
        &mut self,
        link: Link,
        place: Place,
        now: Now,
    ) -> Result<GestureStamp, Refusal> {
        self.check_sound()?;
        let author = self.author_of(link)?;
        self.check_hand_is_free(author)?;
        // Пробу собирает код, который видит документ целиком, и держится она на всех этих правах сразу.
        let variant = self.variant_at(link, Where::Chosen)?;
        let site = self.site(link, variant, now)?;
        let deed = Deed::new("gesture.own", &());
        let needs = site.own_code().into_iter();
        let needs: Vec<_> = needs.map(|need| need.for_deed(&deed)).collect();
        let permits = self.hub.authorize_all(link, &needs, now)?;
        let permit = Permit::of_all(permits).ok_or_else(unexpected)?;
        let new = NewHand {
            link,
            gesture: None,
            variant,
            place,
            kind: HandKind::Own,
        };
        self.start_hand(author, new, permit, now)
    }

    /// `None` — жест подвинули другим путём.
    fn put_own(
        &mut self,
        link: Link,
        draft: GestureDraft,
        (author, told): (Author, Told),
    ) -> Result<Option<GestureStamp>, Refusal> {
        let is_open = self.open_hand(link).map(|hand| hand.is_some());
        let draft = self.keep_if(is_open.map(drop), draft)?;
        let hand = self.hands.get(&author);
        let branch = hand.and_then(|hand| self.branches.get_mut(hand.variant));
        let Some(branch) = branch else {
            self.spent.leave((draft, told));
            return Ok(None);
        };
        let Ok(stamp) = branch.editor.put_gesture(draft) else {
            self.spent.leave(told);
            return Ok(None);
        };
        if let Some(hand) = self.hands.get_mut(&author) {
            let former = std::mem::replace(&mut hand.told, told);
            self.spent.leave(former);
        }
        Ok(Some(stamp))
    }
}

/// Отказ словами языка: такой же получил бы за эти команды чужой клиент.
pub(super) fn refusal_of_own(
    cause: Option<CommandError>,
    ran: &[EditorCommand],
    unborn: &Unborn,
) -> Refusal {
    let Some(cause) = cause else {
        return Refusal::new(RefusalCode::NotAllowedHere).because(reasons::REFUSED_BY_AUTHOR);
    };
    let sent = operations::record(ran);
    let refusal = Refusal::from(PackageFault::from(cause).of(&sent));
    unborn.refusal(Refusal {
        command: refusal.command.or(ran.len().checked_sub(1)),
        ..refusal
    })
}

fn repeated<T, E>(reply: Reply) -> Result<Once<T>, Refused<E>> {
    match reply {
        Reply::Receipt(receipt) => Ok(Once::Before(receipt)),
        Reply::Refused(refusal) => Err(Arc::unwrap_or_clone(refusal).into()),
        // Под ключом правки лежит действие: ключ у клиента один на двоих.
        Reply::Done(_) => Err(mismatch().into()),
    }
}

/// Отказ на просьбу без ключа: прежних ответов у неё не бывает.
fn refusal_in(reply: Reply) -> Refusal {
    match reply {
        Reply::Refused(refusal) => Arc::unwrap_or_clone(refusal),
        Reply::Receipt(_) | Reply::Done(_) => unexpected(),
    }
}

/// Такого ответа здесь не бывает. Молчать об этом нельзя, а падать из-за этого незачем.
pub(super) fn unexpected() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}

/// Правка своего кода: окно и встроенные части видят документ целиком.
fn own_edit() -> Deed {
    Deed::new("edit.own", &())
}
