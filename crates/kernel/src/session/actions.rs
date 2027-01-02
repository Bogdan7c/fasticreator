//! Действия вне документа и ресурсы на время. Делает их программа, а права, повторы и работы ведёт сессия.
use super::{
    Session,
    files::{Demands, Purpose},
    host::ProjectTurn,
    lock::shielded,
    package::{Case, Halt},
    ports::{Acted, Asked, LentBytes, Prepared, Remembered, Supply, Wanted, not_available},
    reads::{Frozen, address},
    sent::answer_in,
    state::{Ground, Inside},
};
use crate::{
    clients::Link,
    detail::ToldRefusal,
    events::News,
    jobs::{JobOrder, JobSeries, SeriesLook, StopFlag},
    leases::Reserved,
    operations::{Fingerprint, Kept},
    reasons, record,
    rights::{Deed, Need, Permit, Warrant},
    time::Now,
};
use operations::Access;
use protocol::{
    Action, ActsOn, Bytes, Capability, CapabilityKind, Decision, EditMode, EventBody, EventNumber,
    HistoryEffect, InputVersions, JobId, Lease, Place, Refusal, RefusalCode, Request, ResourceId,
    Right, Value,
};
use serde_json::json;
use std::{any::Any, convert::Infallible, sync::Arc};

/// Отменить работу. Делает это сама сессия: реестр работ у неё.
const CANCEL_JOB: &str = "job.cancel";

/// Действия самой сессии.
pub fn own_actions() -> Vec<Capability> {
    let mut all = super::variants::capabilities();
    all.push(Capability {
        id: CANCEL_JOB.to_owned(),
        kind: CapabilityKind::Action,
        summary: "Отменяет свою работу. Владелец отменяет любую.".to_owned(),
        input: json!({
            "type": "object",
            "properties": {"job": {"type": "integer", "minimum": 1}},
            "required": ["job"],
            "additionalProperties": false,
        }),
        output: json!({"type": "null"}),
        rights: Vec::new(),
        // Работа принадлежит тому, кто её заказал, а не ветке.
        rights_by_input: Vec::new(),
        acts_on: ActsOn::Whole,
        history: HistoryEffect::None,
        can_cancel: false,
        refusals: [
            reasons::JOB_NOT_CANCELLABLE,
            reasons::JOB_IS_OVER,
            reasons::JOB_FORGOTTEN,
        ]
        .map(str::to_owned)
        .to_vec(),
    });
    all
}

type Halted = Halt<Infallible>;

/// Кусок байтов аренды.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub offset: u64,
    /// Сколько байтов в ресурсе всего.
    pub total: u64,
    pub bytes: Bytes,
}

/// Действию разрешили начаться.
struct Admission {
    permits: Vec<Permit>,
    /// То же разрешением, которое гаснет от отзыва. Заводят его при приёме просьбы: пока службу составляют, работы в очереди ещё
    /// нет и остановить нечего, а отобранное и возвращённое право прежнюю просьбу не оживляет.
    warrant: Option<Warrant>,
    /// При каком проекте.
    world: u64,
    /// Сколько работ возьмут из одной просьбы.
    jobs_at_most: usize,
}

impl Admission {
    /// Какие права выданы на это дело.
    fn rights(&self) -> Vec<Right> {
        let needs = self.permits.iter().flat_map(Permit::needs);
        needs.map(|need| need.right).collect()
    }
}

/// Чем действие кончилось. Составлено снаружи: ответ бывает велик.
enum Ended {
    Done(Arc<Value>, Kept),
    /// Заказ и знак, с которым работа родится.
    Ordered(Box<JobOrder>, StopFlag),
    OrderedAll(Box<JobSeries>, StopFlag),
    Refused(ToldRefusal, Kept),
}

impl Ended {
    fn of(acted: Result<Acted, Refusal>, stop: StopFlag) -> Self {
        match acted {
            Ok(Acted::Done(output)) => {
                let output = Arc::new(output);
                Self::Done(Arc::clone(&output), Kept::done(output))
            }
            Ok(Acted::Ordered(order)) => Self::Ordered(order, stop),
            Ok(Acted::OrderedAll(series)) => Self::OrderedAll(series, stop),
            Err(refusal) => Self::refused(refusal),
        }
    }

    fn refused(refusal: Refusal) -> Self {
        let told = ToldRefusal::from(refusal);
        Self::Refused(told.clone(), told.into())
    }
}

impl Inside {
    /// `about` — проект, о котором просили. `None` — до проекта этому действию дела нет.
    fn begin_action(
        &mut self,
        case: &Case,
        demands: &Demands,
        about: Option<ProjectTurn>,
        now: Now,
    ) -> Result<Admission, Halted> {
        let link = case.link;
        self.recall(case, now)?;
        self.check_here(link)?;
        if let Some(about) = about {
            // Пока раскрывали пути, мог открыться другой проект: просили не о нём.
            self.check_world(about.0)?;
        }
        let key = (link.client(), case.operation.clone());
        if self.underway.contains(&key) {
            let underway = Refusal::new(RefusalCode::Busy).because(reasons::OPERATION_UNDERWAY);
            return Err(Halt::Told(underway));
        }
        let permits = self.permit(link, demands, Purpose::of(case), EditMode::Apply, now)?;
        let warrant = Permit::of_all(permits.clone())
            .map(|permit| self.hub.warrant_on(permit, now))
            .transpose()?;
        self.underway.insert(key);
        Ok(Admission {
            permits,
            warrant,
            world: self.world.number,
            jobs_at_most: self.hub.jobs_in_series(),
        })
    }

    /// Дело сделано, что бы за это время ни случилось с клиентом: ответ запоминают, а вернувшийся его получит. Запоминают под
    /// тем же замком, где снимают отметку «ещё делается»: иначе между ними проскочил бы повтор.
    fn end_action(
        &mut self,
        case: &Case,
        action: &Action,
        (admission, ended): (Admission, Ended),
        now: Now,
    ) -> Result<Arc<Value>, Halted> {
        let link = case.link;
        self.underway
            .remove(&(link.client(), case.operation.clone()));
        let Admission {
            permits,
            warrant,
            world,
            ..
        } = admission;
        let needs = permits.iter().flat_map(Permit::needs).collect();
        let (ended, job) = match ended {
            Ended::Ordered(mut order, stop) => {
                order.operation = Some(case.operation.clone());
                // Заказывали для того проекта, при котором действие начали, а сейчас мог открыться другой.
                let belongs = order.belong_to(ProjectTurn(world));
                // Отказали — поручение освобождают уже вне замка: внутри бывает целый проект.
                self.spent.leave(order.errand.clone());
                let mut answer = std::mem::take(&mut order.answer);
                let checked = self
                    .check_still_allowed(warrant.as_ref(), now)
                    .and(belongs)
                    .and_then(|()| self.check_input_of(&order));
                let ordered = checked.and_then(|()| {
                    let ordered = (*order, stop);
                    self.hub.order_permitted_job(link, permits, ordered, now)
                });
                match ordered {
                    Ok(job) => {
                        answer.insert("job".to_owned(), json!(job.0));
                        let output = Arc::new(Value::Object(answer));
                        let kept = Kept::done(Arc::clone(&output));
                        (Ended::Done(output, kept), Some(job))
                    }
                    Err(refusal) => (Ended::refused(refusal), None),
                }
            }
            Ended::OrderedAll(series, stop) => {
                let allowed = (permits, warrant, world);
                let ended = self.end_series(case, allowed, (*series, stop), now);
                // Работ несколько, и названы они в ответе и в событиях самих работ: просьба у всех одна.
                (ended, None)
            }
            other => (other, None),
        };
        let (done, kept) = match ended {
            Ended::Done(output, kept) => {
                record::acted(link.client(), &case.operation);
                let body = EventBody::Acted {
                    action: action.action.clone(),
                    // Человеку у окна одного имени действия мало: «сохранила набор» — не то же, что «сохранила шрифт».
                    shelf: serde_json::from_value(action.input["shelf"].clone()).ok(),
                    job,
                };
                self.hub.publish(News::new(case.cause(), body), now);
                (Ok(output), kept)
            }
            Ended::Refused(told, kept) => {
                let refusal = Refusal::clone(&told.refusal);
                self.hub.publish_refusal(case.cause(), told, now);
                (Err(Halt::Told(refusal)), kept)
            }
            Ended::Ordered(..) | Ended::OrderedAll(..) => {
                return Err(Halt::Told(super::typed::unexpected()));
            }
        };
        // Действие могло открыть другой проект: ответ о нём помнит уже он.
        if let Some(memo) = self.memo_of(case) {
            self.hub.remember(link, &memo, kept.on(needs), now);
        }
        done
    }

    /// Заводит работы заказа, все или ни одной.
    fn end_series(
        &mut self,
        case: &Case,
        (permits, warrant, world): (Vec<Permit>, Option<Warrant>, u64),
        (mut series, stop): (JobSeries, StopFlag),
        now: Now,
    ) -> Ended {
        for own in &mut series.jobs {
            own.order.operation = Some(case.operation.clone());
            // Отказали — поручения освобождают уже вне замка.
            self.spent.leave(own.order.errand.clone());
        }
        let mut answer = std::mem::take(&mut series.answer);
        let mut orders = series.jobs.iter_mut().map(|own| &mut own.order);
        let checked = self
            .check_still_allowed(warrant.as_ref(), now)
            .and_then(|()| {
                orders.try_for_each(|order| {
                    order.belong_to(ProjectTurn(world))?;
                    self.check_input_of(order)
                })
            });
        let ordered = checked.and_then(|()| {
            let ordered = (series, stop);
            self.hub
                .order_permitted_series(case.link, permits, ordered, now)
        });
        match ordered {
            Ok(jobs) => {
                let jobs: Vec<u64> = jobs.into_iter().map(|job| job.0).collect();
                answer.insert("jobs".to_owned(), json!(jobs));
                let output = Arc::new(Value::Object(answer));
                Ended::Done(Arc::clone(&output), Kept::done(output))
            }
            Err(refusal) => Ended::refused(refusal),
        }
    }

    /// Право под заказом то же, что было при приёме просьбы: его не отбирали, пока заказ составляли.
    fn check_still_allowed(&mut self, warrant: Option<&Warrant>, now: Now) -> Result<(), Refusal> {
        let lapsed = warrant.and_then(|warrant| self.hub.lapse_of(warrant, now));
        lapsed.map_or(Ok(()), Err)
    }

    /// Пока действие шло, могли открыть другой проект или убрать ветку, для которой заказали работу. Считать такую было бы зря, а остановить уже
    /// некому.
    fn check_input_of(&self, order: &JobOrder) -> Result<(), Refusal> {
        let Some(project) = order.project else {
            return Ok(());
        };
        self.check_world(project.number())?;
        order
            .input
            .map_or(Ok(()), |input| self.branch(input.variant).map(drop))
    }

    /// Почему ресурса больше не ждут. `None` — ждут, и причина отказа своя.
    fn why_unwanted(&mut self, link: Link, need: &Need, world: u64, now: Now) -> Option<Refusal> {
        let is_open = self.hub.standing(link).map(drop);
        let is_same = is_open.and_then(|()| self.check_world(world));
        let is_here = is_same.and_then(|()| match need.variant {
            Some(variant) => self.branch(variant).map(drop),
            None => Ok(()),
        });
        let verdict = is_here.and_then(|()| self.hub.explain(link, need, now));
        match verdict {
            Ok(verdict) => (verdict.decision == Decision::Deny).then(|| verdict.refusal(need)),
            Err(refusal) => Some(refusal),
        }
    }

    fn lend(
        &mut self,
        link: Link,
        (reserved, world): (Reserved, u64),
        supply: Supply,
        now: Now,
    ) -> Result<Lease, Refusal> {
        let Supply { offer, resource } = supply;
        // Кадр прежнего проекта новому не принадлежит, а убранной ветки — никому.
        let checked = self.check_world(world);
        let checked = checked.and_then(|()| self.branch(offer.variant).map(drop));
        let lent = match checked {
            Ok(()) => self.hub.lend_reserved(link, reserved, offer, now),
            Err(refusal) => {
                self.hub.give_up(reserved, now);
                Err(refusal)
            }
        };
        match lent {
            Ok(lease) => {
                self.lent.insert(lease.id, resource);
                Ok(lease)
            }
            Err(refusal) => {
                // Чужой код в `Drop` под замок не пускают, как и любой другой.
                self.spent.leave(resource);
                Err(refusal)
            }
        }
    }
}

/// Действие, о котором решено всё, что решают в миг просьбы: чьё оно, где, для какой версии. Осталось то, что бывает небыстрым.
pub(super) struct Begun {
    ground: Ground,
    project: ProjectTurn,
    capability: Capability,
    frozen: Vec<Frozen>,
    remembered: Option<Remembered>,
    /// Держится ли просьба за этот проект.
    is_about_project: bool,
    /// Без чего вышедшую из неё работу не начинать.
    after: Vec<JobId>,
    /// Что работа заменила бы при первой просьбе, если эта её повторяет.
    over: Option<Vec<InputVersions>>,
}

/// Что вышло из просьбы к службе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedOrder {
    Job(JobId),
    /// Несколько работ. Номера их идут подряд.
    Series {
        first: JobId,
        count: usize,
    },
}

impl PlacedOrder {
    /// Работа, если она одна.
    pub const fn job(self) -> Option<JobId> {
        match self {
            Self::Job(job) => Some(job),
            Self::Series { .. } => None,
        }
    }

    /// Все работы заказа.
    pub fn jobs(self) -> impl Iterator<Item = JobId> {
        let (first, count) = match self {
            Self::Job(job) => (job, 1),
            Self::Series { first, count } => (first, count),
        };
        (0..count as u64).map(move |at| JobId(first.0.saturating_add(at)))
    }

    fn read(output: &Value) -> Option<Self> {
        if let Some(job) = output.get("job").and_then(Value::as_u64) {
            return Some(Self::Job(JobId(job)));
        }
        let jobs = output.get("jobs")?.as_array()?;
        let first = jobs.first().and_then(Value::as_u64);
        Some(Self::Series {
            first: JobId(first.unwrap_or_default()),
            count: jobs.len(),
        })
    }
}

/// Просьба своего кода к службе: принята, но ещё не составлена. Составляют её вне потока, которому нельзя ждать.
///
/// Повторённую просьбу составлять не надо: её ответ уже помнят. Работа из неё вышла раньше и под прежним знаком, поэтому новым её не отозвать, только по номеру.
pub struct Placing(Rest);

/// Что от просьбы осталось.
enum Rest {
    Compose {
        session: Session,
        case: Box<Case>,
        action: Action,
        begun: Box<Begun>,
        stop: StopFlag,
    },
    Answered(Arc<Value>),
}

impl Placing {
    /// Работа из этой просьбы не начнётся, пока не кончится `job`, а кончится та неудачей или отменой — не начнётся вовсе. Говорит это только свой код: на проводе у программы
    /// есть номер работы и её конец.
    pub fn after(mut self, job: JobId) -> Self {
        if let Rest::Compose { begun, .. } = &mut self.0 {
            begun.after.push(job);
        }
        self
    }

    /// Это повтор, и просит его не человек: право у него — посчитать заново, а не переписать то, что решили позже. Заменить работа вправе только то, что заменила бы первая, `first`, по работам в том же порядке: иначе —
    /// отказ `job.target_changed`.
    pub fn only_over(mut self, first: Vec<InputVersions>) -> Self {
        if let Rest::Compose { begun, .. } = &mut self.0 {
            begun.over = Some(first);
        }
        self
    }

    /// То, что порт запомнил о миге этой просьбы. Тому, кто её повторяет, это держать, пока он ждёт: сама работа к тому времени уже кончилась. `None` — помнить нечего, или ответ на неё уже есть.
    pub fn remembered(&self) -> Option<Remembered> {
        match &self.0 {
            Rest::Compose { begun, .. } => begun.remembered.clone(),
            Rest::Answered(_) => None,
        }
    }

    /// Составляет заказ. Ответ — номер работы или нескольких. Просьбу отозвали раньше — такими они и родятся: отменёнными.
    pub fn place(self) -> Result<PlacedOrder, Refusal> {
        let output = match self.0 {
            Rest::Answered(output) => output,
            Rest::Compose {
                session,
                case,
                action,
                begun,
                stop,
            } => {
                let done = session.fulfil(&case, &action, *begun, stop);
                answer_in(session.concluded(&case, done))?
            }
        };
        PlacedOrder::read(&output).ok_or_else(|| {
            // Действие оказалось не работой: просить о нём этим путём незачем.
            Refusal::new(RefusalCode::NotAllowedHere).because(reasons::ACTION_NOT_AVAILABLE)
        })
    }
}

impl Session {
    /// Начинает заказывать работу от своего кода. Здесь решают только то, что решают мгновенно, и ждать этого можно в кадре окна: версии
    /// входов — те, что сейчас. `stop` — знак, по которому заказ отзывают: [`recall_order`](Self::recall_order).
    pub fn begin_order(
        &self,
        link: Link,
        action: Action,
        stop: StopFlag,
    ) -> Result<Placing, Refusal> {
        let fingerprint = Fingerprint::of(&Request::Act(action.clone()))?;
        let (case, seen) = self.case_of(link, &action, fingerprint)?;
        let begun = self.begin(&case, &action, seen);
        let rest = match self.concluded(&case, begun) {
            Ok(begun) => Rest::Compose {
                session: self.clone(),
                case: Box::new(case),
                action,
                begun: Box::new(begun),
                stop,
            },
            Err(reply) => Rest::Answered(answer_in(Err(reply))?),
        };
        Ok(Placing(rest))
    }

    /// Заказчик передумал, и неважно, успела ли из просьбы выйти работа.
    pub fn recall_order(&self, link: Link, stop: &StopFlag) -> Result<(), Refusal> {
        self.within(|inside, now| inside.hub.recall_order(link, stop, now))
    }

    /// Как дела у заказа из нескольких работ: [`PlacedOrder::Series`]. Стоит одного замка, сколько бы их ни было.
    pub fn look_at_series(
        &self,
        link: Link,
        first: JobId,
        all: usize,
    ) -> Result<SeriesLook, Refusal> {
        self.within(|inside, _| inside.hub.look_at_series(link, first, all))
    }

    /// `seen` — что клиент видел последним. `None` — до проекта этому действию дела нет.
    pub(super) fn act(
        &self,
        case: &Case,
        action: &Action,
        seen: Option<EventNumber>,
    ) -> Result<Arc<Value>, Halted> {
        let id = action.action.as_str();
        if super::variants::is_own_action(id) {
            return self.act_on_variants(case, action);
        }
        if id == CANCEL_JOB {
            return self.cancel_by_action(case, action, seen);
        }
        let begun = self.begin(case, action, seen)?;
        self.fulfil(case, action, begun, StopFlag::default())
    }

    /// Всё, что решают в миг просьбы. Ничего небыстрого здесь нет: ни диска, ни расчёта.
    fn begin(
        &self,
        case: &Case,
        action: &Action,
        seen: Option<EventNumber>,
    ) -> Result<Begun, Halted> {
        let id = action.action.as_str();
        let known = self.actions();
        let capability = known.iter().find(|own| own.id == id);
        let rights = capability.map(|own| own.rights.as_slice());
        let mut acts_on = capability.map_or(ActsOn::OneVariant, |own| own.acts_on);
        if capability.is_some()
            && shielded(|| self.0.ports.actions.is_beside_variants(id, &action.input))?
        {
            acts_on = ActsOn::Whole;
        }
        // Права сверяют в той ветке, о которой просят, а не в той, которую клиент сейчас показывает.
        let named = match capability {
            Some(_) if acts_on == ActsOn::OneVariant => {
                shielded(|| self.0.ports.actions.variant_of(id, &action.input))?
            }
            _ => None,
        };
        let is_job = capability.is_some_and(|own| own.kind == CapabilityKind::Job);
        let (ground, project, frozen) = self.within(|inside, now| {
            let rights = rights.unwrap_or_default().iter().copied();
            let ground = match acts_on {
                ActsOn::OneVariant => {
                    let variant = named.unwrap_or_else(|| inside.chosen_by(case.link));
                    Ground::One(inside.look_first(case, variant, &[], rights, now)?)
                }
                ActsOn::Whole => {
                    inside.look_at_the_whole(case, rights, now)?;
                    Ground::Whole
                }
            };
            if let Some(seen) = seen {
                inside.check_event(seen)?;
            }
            let frozen = match ground {
                _ if !is_job || seen.is_none() => Vec::new(),
                Ground::One(site) => vec![inside.frozen(site.variant)?],
                Ground::Whole => inside.frozen_all(),
            };
            let project = ProjectTurn(inside.world.number);
            Ok::<_, Halted>((ground, project, frozen))
        })?;
        // После снимка, а не до него: более свежие настройки к чуть более старому монтажу безвредны, наоборот нет.
        let remembered = match capability {
            Some(_) => shielded(|| self.0.ports.actions.remembered(id))?,
            None => None,
        };
        let Some(capability) = capability.cloned() else {
            if let Some(refusal) = shielded(|| self.0.ports.actions.why_absent(id))? {
                return Err(refusal.with("action", id).into());
            }
            // Программе без действий назвать нечего вовсе, и это не ошибка в имени.
            let refusal = if known.is_empty() {
                not_available(reasons::ACTION_NOT_AVAILABLE)
            } else {
                Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
            };
            return Err(refusal.with("action", id).into());
        };
        shielded(|| self.0.ports.actions.ready(id))??;
        Ok(Begun {
            ground,
            project,
            capability,
            frozen,
            remembered,
            is_about_project: seen.is_some(),
            after: Vec::new(),
            over: None,
        })
    }

    /// Раскрывает файлы, сверяет права и делает. `stop` — знак, с которым родится работа, если действие ею окажется.
    fn fulfil(
        &self,
        case: &Case,
        action: &Action,
        begun: Begun,
        stop: StopFlag,
    ) -> Result<Arc<Value>, Halted> {
        let Begun {
            ground,
            project,
            capability,
            frozen,
            remembered,
            is_about_project,
            after,
            over,
        } = begun;
        let id = action.action.as_str();
        let port = &self.0.ports.actions;
        let client = case.link.client();
        let more = shielded(|| port.access_for(client, id, &action.input))??;
        // Право, которого нет в описании, человек не видит, выдавая права, и матрица его не проверяет.
        debug_assert!(
            more.iter().all(|access| {
                capability.rights.contains(&access.right)
                    || capability.rights_by_input.contains(&access.right)
            }),
            "{id} спрашивает права, которых нет в его описании: {more:?}"
        );
        let rights = capability.rights.iter();
        let mut demands =
            self.demands_of(ground, rights.map(|right| Access::from(*right)).chain(more))?;
        // Право на файл без имени файла ничего не разрешает: названо и оно, и сам файл — хватит второго. А назовёт файл сама работа — тогда
        // и сверят.
        let named: Vec<_> = demands.files.iter().map(|file| file.right).collect();
        let is_later = shielded(|| port.names_files_later(id))?;
        demands.needs.retain(|need| {
            let is_for_file = matches!(need.right, Right::ReadFiles | Right::WriteFiles);
            need.path.is_some() || !(named.contains(&need.right) || is_later && is_for_file)
        });
        let about = is_about_project.then_some(project);
        let admission =
            self.within(|inside, now| inside.begin_action(case, &demands, about, now))?;
        let asked = Asked {
            project,
            client: case.link.client(),
            operation: case.operation.clone(),
            variant: ground.variant(),
            frozen,
            remembered,
            files: demands.files,
            rights: admission.rights(),
            warrant: admission.warrant.clone(),
            jobs_at_most: admission.jobs_at_most,
        };
        let acted = shielded(|| port.perform(&asked, id, &action.input));
        // Что успело выполниться до падения, не знает никто. Повторять такое само собой нельзя.
        let acted = acted.unwrap_or_else(|_| {
            Err(Refusal::new(RefusalCode::OutcomeUnknown).because(reasons::ACTION_CRASHED))
        });
        let acted = acted.and_then(|acted| match &over {
            Some(first) => acted.only_over(first),
            None => Ok(acted),
        });
        let acted = acted.map(|acted| acted.starting_after(&after));
        let ended = Ended::of(acted, stop);
        self.within(|inside, now| inside.end_action(case, action, (admission, ended), now))
    }

    fn cancel_by_action(
        &self,
        case: &Case,
        action: &Action,
        seen: Option<EventNumber>,
    ) -> Result<Arc<Value>, Halted> {
        self.within(|inside, now| {
            inside.look_at_the_whole(case, [], now)?;
            seen.map_or(Ok(()), |seen| inside.check_event(seen))
                .map_err(Halted::from)
        })?;
        let job = action.input.get("job").and_then(Value::as_u64);
        let job = job.ok_or_else(|| Refusal::new(RefusalCode::Malformed).in_field("job"))?;
        self.within(|inside, now| {
            let admission = inside.begin_action(case, &Demands::default(), None, now)?;
            let cancelled = inside.hub.cancel_job(case.link, JobId(job), now);
            let done = cancelled.map(|()| Acted::Done(Value::Null));
            let ended = Ended::of(done, StopFlag::default());
            inside.end_action(case, action, (admission, ended), now)
        })
    }

    /// Берёт ресурс в аренду: готовит его программа, а срок, место и право считает ядро.
    pub(super) fn acquire(
        &self,
        link: Link,
        resource: &str,
        input: &Value,
        place: &Place,
    ) -> Result<Lease, Refusal> {
        self.within(|inside, _| inside.hub.standing(link).map(drop))?;
        let port = &self.0.ports.resources;
        let right = shielded(|| port.right(resource))?;
        let mut known = self.resources().iter();
        let acts_on = known.find(|own| own.id == resource).map(|own| own.acts_on);
        let need = match acts_on {
            Some(ActsOn::Whole) => Need::new(right),
            Some(ActsOn::OneVariant) | None => Need::new(right).in_variant(place.variant),
        };
        let need = need.for_deed(&Deed::of(resource, &(&place, input)));
        // Рисовать кадр ради того, кому его не отдадут, незачем.
        let (deliveries, frozen) = self.within(|inside, now| {
            let needs = std::slice::from_ref(&need);
            inside.hub.foresee_all(link, needs, now)?;
            Ok::<_, Refusal>((inside.hub.deliveries(link)?, inside.frozen(place.variant)?))
        })?;
        let world = frozen.project.0;
        let wanted = Wanted {
            client: link.client(),
            resource,
            input,
            place: address(place)?,
            deliveries: &deliveries,
            frozen,
        };
        let prepared = shielded(|| port.prepare(&wanted))??;
        let Prepared { bytes, make } = prepared;
        // Места нет — до рисовальщика и микшера просьба не дойдёт.
        let reserved = self.within(|inside, now| {
            inside.check_world(world)?;
            inside.hub.reserve(link, &need, bytes, now)
        })?;
        let made = shielded(|| make(reserved.stop()));
        match made.and_then(|made| made) {
            Ok(mut supply) => {
                // Из какой ветки ресурс, решает просьба: на неё и давали право.
                supply.offer.variant = place.variant;
                self.within(|inside, now| inside.lend(link, (reserved, world), supply, now))
            }
            Err(refusal) => Err(self.within(|inside, now| {
                inside.hub.give_up(reserved, now);
                let unwanted = inside.why_unwanted(link, &need, world, now);
                unwanted.unwrap_or(refusal)
            })),
        }
    }

    /// Сам ресурс под этой арендой: адаптер отдаёт из него байты. Спрашивают перед каждой выдачей — срок мог выйти.
    pub fn resource(
        &self,
        link: Link,
        resource: ResourceId,
    ) -> Result<Arc<dyn Any + Send + Sync>, Refusal> {
        self.within(|inside, now| {
            inside.hub.lease(link, resource, now)?;
            let lent = inside.lent.get(&resource).cloned();
            lent.ok_or_else(|| Refusal::new(RefusalCode::NotFound).because(reasons::LEASE_OVER))
        })
    }

    /// Кусок байтов аренды с места `offset`. Под замком только проверяют срок и право и берут указатель: медленный клиент никого
    /// не держит. Аренда кончилась, а кусок ещё в дороге — он доедет, но всего ресурса за собой не удержит: [`Bytes::piece_of`].
    pub fn fetch(&self, link: Link, resource: ResourceId, offset: u64) -> Result<Piece, Refusal> {
        let lent = self.resource(link, resource)?;
        let most = self.within(|inside, _| inside.limits.largest_piece_bytes);
        let Ok(lent) = lent.downcast::<LentBytes>() else {
            return Err(not_available(reasons::LEASE_HAS_NO_BYTES).with("resource", resource.0));
        };
        let total = lent.0.len() as u64;
        // Пустой ресурс честно отдаёт пустой кусок, а место за краем — ошибка просившего.
        if offset > 0 && offset >= total {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(reasons::LEASE_ENDED_BEFORE)
                .in_field("offset")
                .with("total", total));
        }
        let place = |bytes: u64| usize::try_from(bytes).unwrap_or(usize::MAX);
        Ok(Piece {
            offset,
            total,
            bytes: Bytes::piece_of(&lent.0, place(offset), place(most.get())),
        })
    }
}
