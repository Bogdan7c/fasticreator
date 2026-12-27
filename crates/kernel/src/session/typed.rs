//! Вход для кода внутри программы: окна и помощников. Перевода в текст нет, а путь у правки тот же, что у чужого клиента:
//! права, записи, события, журнал и повторы.
use super::{
    Session,
    gestures::Commit,
    history::{Disputed, Turn},
    lock::shielded,
    package::{Carried, Entry, Halt, Means, Name, Order, Unready, report_by_snapshots},
    state::{Hand, Inside, told},
};
use crate::{
    clients::Link,
    operations::{Fingerprint, Reply},
    reasons,
    rights::Need,
    time::Now,
};
use document::{
    editor::{
        Batch, CommandError, CommandOutcome, Conflict, Direction, DocumentChange, DocumentRevision,
        EditorCommand, GestureOutcome, GestureStamp, HistoryOutcome, Unprepared,
    },
    model::{dispute::Unit, project::Place},
};
use operations::{Account, fault_of_gesture};
use protocol::{EditMode, GestureId, OperationId, Receipt, Refusal, RefusalCode, Right};

/// Правка своими типами.
#[derive(Clone, Debug, Default)]
pub struct Package {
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
    Before(Box<Receipt>),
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
            let author = inside.author_of(link)?;
            let draft = inside.editor.gesture_draft(author);
            Ok::<_, Refusal>(draft.is_some_and(|draft| draft.place() == place))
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
    pub fn run<T, E: From<CommandError>>(
        &self,
        link: Link,
        package: &Package,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<(CommandOutcome, T), Refused<E>> {
        match self.run_named(link, package, Name::Unnamed, commands)? {
            Once::Done(outcome, told) => Ok((outcome, told)),
            // Повторов у безымянной не бывает.
            Once::Before(_) => Err(unexpected().into()),
        }
    }

    /// То же под ключом повтора: сколько раз её ни пришли, применится она однажды. `fingerprint` отличает повтор от другой
    /// правки под тем же ключом.
    pub fn run_once<T, E: From<CommandError>>(
        &self,
        link: Link,
        (operation, fingerprint): (OperationId, Fingerprint),
        package: &Package,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<Once<T>, Refused<E>> {
        let name = Name::Given(operation, fingerprint);
        self.run_named(link, package, name, commands)
    }

    fn run_named<T, E: From<CommandError>>(
        &self,
        link: Link,
        package: &Package,
        name: Name,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
    ) -> Result<Once<T>, Refused<E>> {
        let order = Order {
            link,
            name,
            place: package.place,
            expected: package.seen.map(told),
            mode: EditMode::Apply,
            means: Means::Commands,
            entry: package
                .completes
                .map_or(Entry::Own, |since| Entry::Completes(told(since))),
            label: None,
        };
        let done = self.carry_out(
            &order,
            |_| Ok(package.reads.clone()),
            commands,
            |stand, ready, _| report_by_snapshots(stand.current(), ready.document()),
        );
        match done {
            Ok(Carried {
                outcome: Some(outcome),
                told,
                ..
            }) => Ok(Once::Done(outcome, told)),
            Ok(_) => Err(unexpected().into()),
            Err(halt) => self.refused(&order, halt),
        }
    }

    fn refused<T, E>(&self, order: &Order, halt: Halt<Unready<E>>) -> Result<Once<T>, Refused<E>> {
        let close = |refusal: Refusal| {
            self.close_refused(order.link, &order.name, order.expected, refusal, None)
        };
        Err(match halt {
            Halt::Repeated(reply) => return repeated(*reply),
            Halt::Told(refusal) => refusal.into(),
            Halt::Refused(refusal) => close(refusal).into(),
            // Чем именно не угодила команда, вызвавший узнаёт из ответа, а журналу и владельцу хватает самого отказа.
            Halt::Failed(unready) => match unready.why {
                Unprepared::Refused(cause) => {
                    close(Refusal::new(RefusalCode::NotAllowedHere));
                    Refused::ByDocument(cause)
                }
                Unprepared::Conflict(conflict) => {
                    close(super::disputes::refusal_of(&conflict, &unready.sight));
                    Refused::Conflict(conflict)
                }
                Unprepared::Overtaken { conflict, .. } => {
                    close(super::disputes::refusal_of(&conflict, &unready.sight));
                    Refused::Conflict(conflict)
                }
            },
        })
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
            link,
            name: &Name::Unnamed,
            expected: None,
            direction,
        };
        match self.turn(&turn) {
            Ok(Carried {
                outcome: Some(outcome),
                ..
            }) => Ok(HistoryOutcome::Restored(outcome)),
            Ok(_) | Err(Halt::Repeated(_)) => Err(unexpected()),
            Err(Halt::Refused(refusal))
                if refusal.reason.as_deref() == Some(reasons::HISTORY_ENDED) =>
            {
                Ok(HistoryOutcome::NothingToDo)
            }
            Err(Halt::Failed(disputed)) => {
                let Disputed { conflict, sight } = *disputed;
                let refusal = super::disputes::refusal_of(&conflict, &sight);
                self.close_refused(link, &Name::Unnamed, None, refusal, None);
                Ok(HistoryOutcome::Disputed(conflict))
            }
            Err(Halt::Told(refusal) | Halt::Refused(refusal)) => Err(refusal),
        }
    }

    /// Дальнейший набор текста начнёт свою запись истории.
    pub fn finish_typing(&self, link: Link) -> Result<(), Refusal> {
        self.within(|inside, _| {
            let author = inside.author_of(link)?;
            inside.editor.finish_typing_by(author);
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
        mut shift: impl FnMut(&mut document::editor::GestureDraft) -> Result<(DocumentChange, T), E>,
    ) -> Result<Frame<T>, Refused<E>> {
        let attempts = self.within(|inside, _| inside.limits.attempts.get());
        for _ in 0..attempts {
            let draft = self.within(|inside, _| {
                inside.check_sound()?;
                let author = inside.author_of(link)?;
                Ok::<_, Refusal>(inside.editor.gesture_draft(author))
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
            let put = self.within(|inside, _| {
                let stamp = inside.editor.put_gesture(draft).ok()?;
                let author = inside.author_of(link).ok()?;
                let hand = inside.hands.get_mut(&author)?;
                hand.told = stamp;
                Some(stamp)
            });
            if let Some(stamp) = put {
                return Ok(Frame {
                    outcome,
                    stamp,
                    told,
                });
            }
        }
        Err(Refusal::new(RefusalCode::Busy)
            .because(reasons::DOCUMENT_MOVES_ON)
            .into())
    }

    /// Отпустили: весь жест становится одной записью истории.
    pub fn commit_gesture(&self, link: Link) -> Result<GestureOutcome, Refusal> {
        let (hand, is_owner) = self.within(|inside, _| {
            let author = inside.author_of(link)?;
            let hand = inside.hands.get(&author).cloned();
            Ok::<_, Refusal>((hand, inside.is_owner(link)))
        })?;
        let Some(hand) = hand else {
            return Ok(GestureOutcome::AlreadyClosed);
        };
        let commit = Commit {
            link,
            gesture: hand.gesture,
            number: hand.number,
            name: &Name::Unnamed,
        };
        // Человек видит то, что подтверждает, и отпускает мышь один раз. Помощник на картинку не смотрит: у него спросят и
        // окончательные ответы служб, и ту ли пробу он подтверждает.
        let done = if is_owner {
            self.commit_as_shown(&commit)
        } else {
            self.commit_hand(&commit)
        };
        match done {
            Ok((_, Some(outcome))) => Ok(GestureOutcome::Committed(outcome)),
            Ok((_, None)) => Ok(GestureOutcome::NothingChanged),
            Err(Halt::Failed(outcome)) => Ok(*outcome),
            Err(Halt::Told(refusal) | Halt::Refused(refusal)) => Err(refusal),
            Err(Halt::Repeated(_)) => Err(unexpected()),
        }
    }

    pub fn cancel_gesture(&self, link: Link) -> Result<GestureOutcome, Refusal> {
        self.within(|inside, _| {
            let author = inside.author_of(link)?;
            let outcome = inside.editor.cancel_gesture_by(author);
            inside.close_hand(link, author);
            Ok(outcome)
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
        let need = Need::new(Right::EditDirectly).in_variant(super::MAIN);
        let permit = self.hub.authorize(link, &need, now)?;
        let opened = self.editor.begin_gesture_by(author, place);
        let stamp = opened.map_err(|error| Refusal::from(fault_of_gesture(error)))?;
        // Своих номеров у жестов окна нет. Счёт документа ведёт их один на всех, поэтому двух одинаковых не бывает.
        let gesture = GestureId(stamp.gesture);
        if let Err(refusal) = self.hub.begin_gesture(gesture, permit, now) {
            self.editor.cancel_gesture_by(author);
            return Err(refusal);
        }
        let hand = Hand {
            client: link.client(),
            gesture,
            place: operations::place_name(place, super::MAIN),
            number: 0,
            shown: None,
            told: stamp,
            names: Account::default(),
        };
        self.hands.insert(author, hand);
        Ok(stamp)
    }
}

fn repeated<T, E>(reply: Reply) -> Result<Once<T>, Refused<E>> {
    match reply {
        Reply::Receipt(receipt) => Ok(Once::Before(receipt)),
        Reply::Refused(refusal) => Err(Refused::ByKernel(refusal)),
        // Под ключом правки лежит действие: ключ у клиента один на двоих.
        Reply::Done(_) => Err(Refusal::new(RefusalCode::OperationMismatch)
            .because(reasons::OPERATION_CHANGED)
            .into()),
    }
}

/// Такого ответа здесь не бывает. Молчать об этом нельзя, а падать из-за этого незачем.
fn unexpected() -> Refusal {
    Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
}
