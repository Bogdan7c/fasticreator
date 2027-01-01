//! Одна правка от начала до конца. Путь у неё один, кто бы её ни прислал: чужой клиент текстом или окно своими типами.
//!
//! ```text
//! под замком   повтор? → живо ли подключение → права → откуда правят
//! снаружи      исполнить пакет на снимке, сравнить, взвесить, составить ответ и новость
//! под замком   повтор? → права ещё раз → выпустить → новость → запомнить ответ
//! ```
//!
//! Документ успел уйти вперёд — снаружи готовят заново, но не вечно ([`SessionLimits::attempts`](crate::SessionLimits)).
use super::{
    Session,
    disputes::Sight,
    files::{Demands, Purpose, access_of_all},
    lock::shielded,
    state::{Ground, Inside, Site, Where, told},
    waiting::Awaited,
};
use crate::{
    clients::Link,
    detail::ToldRefusal,
    events::Cause,
    operations::{BasedOn, Fingerprint, Kept, Recall, Reply},
    reasons, record,
    rights::{Deed, Need, Permit},
    time::Now,
};
use document::{
    editor::{
        Author, Batch, CommandError, CommandOutcome, EditorCommand, Operation as Named, Ready,
        Signature, Standpoint, Unprepared,
    },
    model::{
        dispute::Unit,
        project::{Place, Project},
    },
};
use operations::{Report, Unborn, label_of, touched_between};
use protocol::{
    Change, Command, EditMode, EventBody, GestureId, Named as Created, OperationId, Receipt,
    Refusal, RefusalCode, Revision, Right, Touched, VariantId,
};
use std::{cell::RefCell, convert::Infallible, sync::Arc};

/// Чья это просьба и как её узнать, если пришлют ещё раз.
#[derive(Clone, Debug)]
pub(super) struct Case {
    pub link: Link,
    /// Имя операции. Не назвал её клиент — имя дала сессия: по нему её отменяют и находят в журнале.
    pub operation: OperationId,
    /// `None` — повторять нечем: имя дала сессия.
    pub key: Option<Key>,
    /// Пробный прогон. Ключа он не занимает — под ним ещё придёт сама правка, — а об отказе знает один клиент.
    pub is_trial: bool,
    /// Что делают и с чем: согласие «один раз» достаётся только этому.
    pub deed: Deed,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Key {
    pub fingerprint: Fingerprint,
    pub based_on: Since,
}

/// По чему поздний повтор отличают от новой просьбы.
#[derive(Clone, Copy, Debug)]
pub(super) enum Since {
    Seen(BasedOn),
    /// Подтверждают этот жест: пока он открыт, подтверждения ещё не было.
    Gesture(GestureId),
    /// Дело не проекта, а самой программы: оно переживает и смену проекта. Повторить его безвредно, и отличать повтор незачем.
    Program,
}

impl Case {
    /// Право, которого требует это дело: с именем операции и самим делом.
    pub fn need(&self, need: Need) -> Need {
        need.for_operation(self.operation.clone())
            .for_deed(&self.deed)
    }

    /// Чья это правка, какой операцией и когда.
    pub fn signature(&self, author: Author, now: Now) -> Signature {
        let signature = Signature::named(author, Named::new(self.operation.as_str()));
        match now.calendar() {
            Some(made_at) => signature.at(made_at),
            None => signature,
        }
    }

    /// Просьба чужого клиента под его ключом.
    pub fn sent(
        link: Link,
        operation: &OperationId,
        fingerprint: Fingerprint,
        based_on: Since,
        deed: Deed,
    ) -> Self {
        record::received(link.client(), operation);
        Self {
            link,
            operation: operation.clone(),
            key: Some(Key {
                fingerprint,
                based_on,
            }),
            is_trial: false,
            deed,
        }
    }

    /// Просьба без ключа: повторить её нечем.
    pub fn unnamed(link: Link, operation: OperationId, deed: Deed) -> Self {
        record::received(link.client(), &operation);
        Self {
            link,
            operation,
            key: None,
            is_trial: false,
            deed,
        }
    }

    /// Та же просьба, но пробному прогону ключ не нужен: под ним ещё придёт она сама.
    pub fn in_mode(&self, mode: EditMode) -> Self {
        let is_trial = mode == EditMode::DryRun;
        Self {
            is_trial,
            key: self.key.filter(|_| !is_trial),
            ..self.clone()
        }
    }

    pub fn cause(&self) -> Cause {
        Cause::operation(self.link.client(), self.operation.clone())
    }
}

/// Просьба, которую надо выполнить: кто, где, от какой версии и на каких правах.
pub(super) struct Order {
    pub case: Case,
    pub variant: Where,
    pub place: Place,
    /// Версия, которую видел клиент. `None` — нынешняя: окно правит то, что показывает.
    pub expected: Option<Revision>,
    pub mode: EditMode,
    pub means: Means,
    pub entry: Entry,
    /// Как клиент сам назвал запись истории.
    pub label: Option<String>,
}

/// Каких прав операция требует.
pub(super) enum Means {
    /// Их видно по присланному тексту.
    Sent(Demands),
    /// Команды собирает код внутри программы. Он видит документ целиком, поэтому и прав ему нужно столько же, сколько
    /// снимку, а чего требуют сами команды, видно, когда пакет исполнен.
    OwnCode,
}

/// Куда правка ляжет в истории.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Own,
    /// Дописать прошлую запись автора, если после этой версии документ никто не трогал.
    Completes(Revision),
}

/// Правка принята.
pub(super) struct Carried<T> {
    pub outcome: Option<CommandOutcome>,
    pub told: T,
    pub receipt: Receipt,
}

/// Дело не вышло. `F` — то, о чём подробности знает только сам документ.
pub(super) enum Halt<F> {
    /// Уже выполнена раньше.
    Repeated(Reply),
    /// Рассказывать об этом и запоминать нечего: ядро рассказало само, или подключения больше нет.
    Told(Refusal),
    Refused(ToldRefusal),
    Failed(Box<F>),
}

impl Halt<Infallible> {
    /// Тот же отказ там, где бывают и другие.
    pub fn widened<F>(self) -> Halt<F> {
        match self {
            Self::Repeated(reply) => Halt::Repeated(reply),
            Self::Told(refusal) => Halt::Told(refusal),
            Self::Refused(told) => Halt::Refused(told),
            Self::Failed(never) => match *never {},
        }
    }
}

impl<F> Halt<F> {
    /// О неудаче, подробности которой знает только тот, кто дело готовил, рассказывают здесь: `close` запоминает её и отдаёт
    /// отказ — или прежний ответ, если та же просьба успела пройти соседним путём.
    pub fn settled(self, close: impl FnOnce(F) -> Result<Arc<Refusal>, Reply>) -> Halt<Infallible> {
        match self {
            Self::Repeated(reply) => Halt::Repeated(reply),
            Self::Told(refusal) => Halt::Told(refusal),
            Self::Refused(told) => Halt::Refused(told),
            Self::Failed(why) => match close(*why) {
                Ok(refusal) => Halt::Told(Arc::unwrap_or_clone(refusal)),
                Err(reply) => Halt::Repeated(reply),
            },
        }
    }
}

impl<F> From<Refusal> for Halt<F> {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal.into())
    }
}

/// Правку не подготовить, и всё, что нужно, чтобы рассказать почему.
pub(super) struct Unready<E> {
    pub why: Unprepared<E>,
    /// Где правили.
    pub place: Place,
    pub sight: Sight,
    /// Номера созданного, которые так и остались ничьими.
    pub unborn: Unborn,
    /// Права, на которых просьбу приняли: на них держится и ответ на неё.
    pub needs: Vec<Need>,
    /// Что из пакета успело исполниться и команда, на которой он споткнулся.
    pub ran: Vec<EditorCommand>,
}

/// Клиента пустили к документу.
struct Admitted {
    site: Site,
    author: Author,
    permits: Vec<Permit>,
    stand: Standpoint,
    world: u64,
    attempts: u32,
    sight: Sight,
    is_owner: bool,
}

/// То, что составлено снаружи и под замком только расходится по местам. Версии в квитанциях ещё нет: её назовёт выпуск.
pub(super) struct Composed {
    /// Для новости.
    pub touched: Vec<Touched>,
    /// Для клиента.
    pub receipt: Receipt,
    /// Для памяти о повторах.
    pub kept: Kept,
}

impl Composed {
    pub fn of(receipt: Receipt, permits: &[Permit]) -> Self {
        let kept = Kept::from(receipt.clone());
        Self::remembering(receipt, kept, permits)
    }

    /// То же, когда повтору отвечают не квитанцией, а ответом действия.
    pub fn remembering(receipt: Receipt, kept: Kept, permits: &[Permit]) -> Self {
        Self {
            touched: receipt.touched.clone(),
            kept: kept.on(permits.iter().flat_map(Permit::needs).collect()),
            receipt,
        }
    }
}

/// Правка, готовая выйти.
struct Release {
    ready: Ready,
    label: String,
    composed: Composed,
}

enum Step {
    Released(Box<CommandOutcome>, Receipt),
    /// Документ ушёл вперёд: вот откуда готовить заново.
    Again(Box<Standpoint>),
}

impl Inside {
    /// Первый взгляд на просьбу чужого клиента: не повтор ли это, живо ли подключение, не слишком ли она велика и может ли
    /// клиент просить о таком вообще. Дальше уже идут на диск, в документ и к программе.
    ///
    /// Повтор раньше всего остального: что бы ни случилось с тех пор с подключением, правами и пределами, ответ на сделанное —
    /// прежний ответ.
    pub fn look_first<F>(
        &mut self,
        case: &Case,
        variant: VariantId,
        commands: &[Command],
        rights: impl IntoIterator<Item = Right>,
        now: Now,
    ) -> Result<Site, Halt<F>> {
        self.recall(case, now)?;
        self.check_here(case.link)?;
        check_size(commands, self.limits.commands_in_edit)?;
        let site = self.site(case.link, variant, now)?;
        self.check_rights_at_all((case.link, site), Some(&case.operation), rights, now)?;
        // Есть ли такая ветка, узнаёт только тот, кому можно в неё заглянуть.
        self.branch(variant)?;
        Ok(site)
    }

    /// То же, когда просят о всём проекте: ни ветки, ни команд у такой просьбы нет.
    pub fn look_at_the_whole<F>(
        &mut self,
        case: &Case,
        rights: impl IntoIterator<Item = Right>,
        now: Now,
    ) -> Result<(), Halt<F>> {
        self.recall(case, now)?;
        self.check_here(case.link)?;
        let whole = (case.link, Ground::Whole);
        self.check_rights_at_all(whole, Some(&case.operation), rights, now)?;
        Ok(())
    }

    fn admit<F>(&mut self, order: &Order, now: Now) -> Result<Admitted, Halt<F>> {
        let link = order.case.link;
        self.recall(&order.case, now)?;
        self.check_here(link)?;
        let author = self.author_of(link)?;
        self.check_sound()?;
        let variant = self.variant_at(link, order.variant)?;
        let site = self.site(link, variant, now)?;
        let asked = Purpose::of(&order.case);
        let permits = match &order.means {
            Means::Sent(demands) => self.permit(link, demands, asked, order.mode, now)?,
            Means::OwnCode => {
                let demands = Demands::of(site.own_code());
                self.permit(link, &demands, asked, order.mode, now)?
            }
        };
        if let Some(Since::Seen(BasedOn::Revision(_, seen))) =
            order.case.key.map(|key| key.based_on)
        {
            // Решали, глядя на прежний проект: в новом это была бы другая правка, даже если споров с ней не искать.
            self.check_seen(variant, seen)
                .map_err(|refusal| refusal.in_field("expected"))?;
        }
        Ok(Admitted {
            site,
            author,
            permits,
            stand: self.standpoint(author, variant, order.expected)?,
            world: self.world.number,
            attempts: self.limits.attempts.get(),
            sight: self.sight_of(link, variant, now)?,
            is_owner: self.is_owner(link),
        })
    }

    fn may_release<F>(
        &mut self,
        order: &Order,
        admitted: &Admitted,
        now: Now,
    ) -> Result<(), Halt<F>> {
        self.recall(&order.case, now)?;
        self.check_taken(order.case.link)?;
        self.check_world(admitted.world)?;
        self.hub.confirm_all(&admitted.permits, now)?;
        Ok(())
    }

    fn release<F>(
        &mut self,
        order: &Order,
        admitted: &Admitted,
        release: Release,
        now: Now,
    ) -> Result<Step, Halt<F>> {
        let checked = self.may_release(order, admitted, now);
        let Release {
            ready,
            label,
            composed,
        } = self.keep_if(checked, release)?;
        let case = &order.case;
        let signature = case.signature(admitted.author, now).labelled(&label);
        let variant = admitted.site.variant;
        let before = self.revision(variant)?;
        let completes = match order.entry {
            Entry::Completes(since) => self.may_complete(variant, admitted.author, since),
            _ => false,
        };
        let editor = self.editor(variant)?;
        let released = if completes {
            editor.release_completing(ready, &signature)
        } else {
            editor.release(ready, &signature)
        };
        let Ok(outcome) = released else {
            self.spent.leave(composed);
            let stand = self.standpoint(admitted.author, variant, order.expected)?;
            return Ok(Step::Again(Box::new(stand)));
        };
        let revision = told(outcome.revision());
        // Пустая правка документа не меняет: рассказывать другим не о чем.
        let body = (revision != before).then_some(move |touched| EventBody::Edited {
            variant,
            revision,
            label,
            touched,
            from_variant: None,
        });
        if body.is_some() {
            record::applied(case.link.client(), &case.operation, (variant, revision));
        }
        let receipt = self.announce(case, (variant, revision), composed, body, now);
        self.no_longer_waits(case.link.client(), &case.operation);
        Ok(Step::Released(Box::new(outcome), receipt))
    }

    /// Правка, отмена или жест вышли: новость уходит всем, ответ — в память, квитанция — клиенту. Всё это уже составлено, и
    /// здесь его только раздают, сколько бы оно ни весило.
    pub fn announce(
        &mut self,
        case: &Case,
        (variant, revision): (VariantId, Revision),
        composed: Composed,
        body: Option<impl FnOnce(Vec<Touched>) -> EventBody>,
        now: Now,
    ) -> Receipt {
        let Composed {
            touched,
            receipt,
            kept,
        } = composed;
        match body {
            Some(body) => self.tell_version(case.cause(), (variant, revision), body(touched), now),
            None => self.spent.leave(touched),
        }
        let kept = kept.released_as(revision);
        match self.memo_of(case) {
            Some(memo) => self.hub.remember(case.link, &memo, kept, now),
            None => self.spent.leave(kept),
        }
        Receipt {
            revision,
            ..receipt
        }
    }
}

/// Рассказ клиента о пакете и команды, которые тот исполнил.
type Ran<T> = (T, Vec<EditorCommand>);

impl Session {
    /// Выполняет пакет: `commands` собирает его поверх документа и рассказывает о нём, `report` переводит рассказ на язык
    /// клиента, когда известно, что вышло.
    pub(super) fn carry_out<T, E: From<CommandError>>(
        &self,
        order: &Order,
        reads: impl FnOnce(&Standpoint) -> Result<Vec<Unit>, Refusal>,
        commands: impl Fn(&mut Batch) -> Result<T, E>,
        report: impl Fn(&Standpoint, &Ready, &T, VariantId) -> Report,
    ) -> Result<Carried<T>, Halt<Unready<E>>> {
        let mut admitted = self.within(|inside, now| inside.admit(order, now))?;
        let reads = reads(&admitted.stand)?;
        // Окно видит, на что соглашается, и ему хватает прошлого ответа службы. Остальным нужен окончательный.
        let is_shown = admitted.is_owner && matches!(order.means, Means::OwnCode);
        let ground = |stand: Standpoint| if is_shown { stand.as_shown() } else { stand };
        admitted.stand = ground(admitted.stand);
        // Команды помнит сам пакет: чужой код, который его собирает, до них не доберётся.
        let ran = RefCell::new(Vec::new());
        let keeping = |batch: &mut Batch| -> Result<Ran<T>, E> {
            batch.keep_commands();
            let told = commands(batch);
            let passed = batch.commands().iter();
            let stumbled = batch.stumbled().map(|(command, _)| command);
            let all: Vec<_> = passed.chain(stumbled).cloned().collect();
            ran.replace(all.clone());
            Ok((told?, all))
        };
        for _ in 0..admitted.attempts {
            let prepared = shielded(|| admitted.stand.prepare(order.place, &reads, keeping))?;
            let (ready, (told, all)) = prepared.map_err(|why| {
                Halt::Failed(Box::new(Unready {
                    why,
                    place: order.place,
                    sight: admitted.sight.clone(),
                    unborn: Unborn::beyond(admitted.stand.current()),
                    needs: admitted.permits.iter().flat_map(Permit::needs).collect(),
                    ran: ran.take(),
                }))
            })?;
            let report = report(&admitted.stand, &ready, &told, admitted.site.variant);
            let receipt = receipt(order, &admitted.stand, report);
            if order.mode == EditMode::DryRun {
                return Ok(Carried {
                    outcome: None,
                    told,
                    receipt,
                });
            }
            self.check_commands(order, &mut admitted, &all)?;
            let release = Release {
                ready,
                label: order.label.clone().unwrap_or_else(|| label_of(&all)),
                composed: Composed::of(receipt, &admitted.permits),
            };
            let step = self.within(|inside, now| inside.release(order, &admitted, release, now))?;
            match step {
                Step::Released(outcome, receipt) => {
                    self.tidy();
                    return Ok(Carried {
                        outcome: Some(*outcome),
                        told,
                        receipt,
                    });
                }
                Step::Again(stand) => admitted.stand = ground(*stand),
            }
        }
        Err(moves_on(admitted.attempts).into())
    }

    /// Права, которых требуют сами команды: файл с диска, чужой шейдер. У владельца есть все.
    fn check_commands<F>(
        &self,
        order: &Order,
        admitted: &mut Admitted,
        commands: &[EditorCommand],
    ) -> Result<(), Halt<F>> {
        if admitted.is_owner || !matches!(order.means, Means::OwnCode) {
            return Ok(());
        }
        let more =
            self.permit_own_commands(&order.case, admitted.site, commands, &admitted.permits)?;
        admitted.permits.extend(more);
        Ok(())
    }

    /// Разрешения на команды, которые собрал код внутри программы, сверх тех, что у него уже есть.
    pub(super) fn permit_own_commands<F>(
        &self,
        case: &Case,
        site: Site,
        commands: &[EditorCommand],
        held: &[Permit],
    ) -> Result<Vec<Permit>, Halt<F>> {
        let is_held = |right: Right| {
            let mut held = held.iter().flat_map(Permit::needs);
            held.any(|need| need.right == site.need(right).right && need.path.is_none())
        };
        let mut access = access_of_all(&operations::record(commands));
        access.retain(|one| one.path.is_some() || !is_held(one.right));
        if access.is_empty() {
            return Ok(Vec::new());
        }
        let rights: Vec<_> = access.iter().map(|one| one.right).collect();
        let (link, operation) = (case.link, Some(&case.operation));
        self.within(|inside, now| {
            inside.check_rights_at_all((link, site), operation, rights, now)
        })?;
        let mut demands = self.demands_of_edit(site, access)?;
        // Второй раз о том же не спрашивают: согласие «один раз» уже потрачено.
        demands.needs.retain(|need| {
            let mut held = held.iter();
            !held.any(|permit| permit.is_for(need))
        });
        // Файл назван через ссылку — правки не будет, и согласия владельца она не тратит. Но куда ссылка ведёт, говорят только
        // тому, кому туда можно.
        let is_real = demands.check_real();
        let mode = if is_real.is_ok() {
            EditMode::Apply
        } else {
            EditMode::DryRun
        };
        let permits = self.within(|inside, now| {
            let asked = Purpose::of(case);
            inside.permit(link, &demands, asked, mode, now)
        })?;
        is_real?;
        Ok(permits)
    }

    /// Чем дело кончилось — ответом. `failed` рассказывает о неудаче, подробности которой знает только сам документ.
    ///
    /// `Err` — отказ или прежний ответ на ту же просьбу.
    pub(super) fn conclude<T, F>(
        &self,
        case: &Case,
        done: Result<T, Halt<F>>,
        failed: impl FnOnce(F) -> Closing,
    ) -> Result<T, Reply> {
        let closing = match done {
            Ok(done) => return Ok(done),
            Err(Halt::Repeated(reply)) => return Err(reply),
            Err(Halt::Told(refusal)) => return Err(Reply::Refused(Arc::new(refusal))),
            Err(Halt::Refused(told)) => Closing::on(Vec::new(), told),
            Err(Halt::Failed(why)) => failed(*why),
        };
        Err(match self.close(case, closing) {
            Ok(refusal) => Reply::Refused(refusal),
            Err(reply) => reply,
        })
    }

    /// Общий конец всякой неудачи: рассказать о ней и запомнить, если повтор обязан получить то же.
    ///
    /// `Err` — та же просьба успела пройти соседним путём, и ответ у них обязан быть один: вот он.
    pub(super) fn close(&self, case: &Case, closing: Closing) -> Result<Arc<Refusal>, Reply> {
        let Closing {
            told,
            needs,
            awaited,
        } = closing;
        if case.is_trial {
            return Ok(told.refusal);
        }
        let kept = Kept::from(told.clone()).on(needs);
        let awaited = awaited.map(Arc::new);
        let is_about_link = told.refusal.reason.as_deref() == Some(reasons::CONNECTION_CLOSED);
        self.within(|inside, now| {
            let memo = inside.memo_of(case);
            if let Some(memo) = &memo
                && let Ok(Recall::Repeated(reply)) = inside.hub.recall(case.link, memo, now)
            {
                return Err(reply);
            }
            // Подключения больше нет, и о самой просьбе это ничего не говорит.
            if !is_about_link {
                inside.hub.publish_refusal(case.cause(), told.clone(), now);
            }
            if let Some(memo) = memo {
                inside.hub.remember(case.link, &memo, kept, now);
            }
            if let Some(awaited) = &awaited {
                inside.await_answers(Arc::clone(awaited));
            }
            Ok(())
        })?;
        if let Some(awaited) = awaited {
            // Ответы могли прийти, пока отказ составляли: тогда о них рассказали бы без этой просьбы.
            self.tell_those(vec![awaited]);
        }
        Ok(told.refusal)
    }
}

/// Отказ и всё, что нужно, чтобы его закрыть.
pub(super) struct Closing {
    pub told: ToldRefusal,
    /// На чём он держится: права, с которыми клиент увидел то, о чём в нём сказано.
    pub needs: Vec<Need>,
    /// Чего просьбе не хватило.
    pub awaited: Option<Awaited>,
}

impl Closing {
    pub fn on(needs: Vec<Need>, told: impl Into<ToldRefusal>) -> Self {
        Self {
            told: told.into(),
            needs,
            awaited: None,
        }
    }
}

/// Предел один для правки и для пробы под рукой: команд в обеих бывает поровну.
pub(super) fn check_size(commands: &[Command], most: u32) -> Result<(), Refusal> {
    if commands.len() <= most as usize {
        return Ok(());
    }
    Err(Refusal::new(RefusalCode::OutOfRange)
        .because(reasons::TOO_MANY_COMMANDS)
        .in_field("commands")
        .with("most", most))
}

/// Документ каждый раз уходил вперёд, пока правку готовили.
pub(super) fn moves_on(attempts: u32) -> Refusal {
    Refusal::new(RefusalCode::Busy)
        .because(reasons::DOCUMENT_MOVES_ON)
        .with("attempts", attempts)
}

fn receipt(order: &Order, stand: &Standpoint, report: Report) -> Receipt {
    let Report {
        created,
        touched,
        consequences,
    } = report;
    Receipt {
        operation: order.case.operation.clone(),
        revision: told(stand.revision()),
        mode: order.mode,
        created,
        touched,
        consequences,
        repeated: false,
        gesture: None,
    }
}

/// Рассказ о правке, команд которой в тексте не было: что стало другим, видно по самим снимкам.
pub(super) fn report_by_snapshots(before: &Project, after: &Project, variant: VariantId) -> Report {
    let touched = touched_between(before, after, variant);
    let created = touched.iter();
    let created = created.filter(|one| one.change == Change::Created);
    Report {
        created: created
            .map(|one| Created {
                name: None,
                object: one.object.clone(),
            })
            .collect(),
        touched,
        consequences: Vec::new(),
    }
}
