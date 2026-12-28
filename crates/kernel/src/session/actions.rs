//! Действия вне документа и ресурсы на время. Делает их программа, а права, повторы и работы ведёт сессия.
use super::{
    Session,
    files::Demands,
    host::name_inputs,
    lock::shielded,
    package::{Case, Halt},
    ports::{Acted, Asked, Supply, not_available},
    state::Inside,
};
use crate::{
    clients::Link,
    detail::ToldRefusal,
    events::News,
    operations::Kept,
    reasons, record,
    rights::{Need, Permit},
    time::Now,
};
use operations::Access;
use protocol::{
    Action, Capability, CapabilityKind, EditMode, EventBody, HistoryEffect, JobId, Lease, Place,
    Refusal, RefusalCode, ResourceId, Value,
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

/// Действию разрешили начаться.
struct Admission {
    permits: Vec<Permit>,
    /// При каком проекте.
    world: u64,
}

/// Чем действие кончилось. Составлено снаружи: ответ бывает велик.
enum Ended {
    Done(Arc<Value>, Kept),
    Ordered(Box<crate::jobs::JobOrder>),
    Refused(ToldRefusal, Kept),
}

impl Ended {
    fn of(acted: Result<Acted, Refusal>) -> Self {
        match acted {
            Ok(Acted::Done(output)) => {
                let output = Arc::new(output);
                Self::Done(Arc::clone(&output), Kept::done(output))
            }
            Ok(Acted::Ordered(order)) => Self::Ordered(order),
            Err(refusal) => Self::refused(refusal),
        }
    }

    fn refused(refusal: Refusal) -> Self {
        let told = ToldRefusal::from(refusal);
        Self::Refused(told.clone(), told.into())
    }
}

impl Inside {
    fn begin_action(
        &mut self,
        case: &Case,
        demands: &Demands,
        now: Now,
    ) -> Result<Admission, Halted> {
        let link = case.link;
        self.recall(case, now)?;
        self.check_here(link)?;
        let key = (link.client(), case.operation.clone());
        if self.underway.contains(&key) {
            let underway = Refusal::new(RefusalCode::Busy).because(reasons::OPERATION_UNDERWAY);
            return Err(Halt::Told(underway));
        }
        let operation = Some(&case.operation);
        let permits = self.permit(link, demands, operation, EditMode::Apply, now)?;
        self.underway.insert(key);
        Ok(Admission {
            permits,
            world: self.world.number,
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
        let Admission { permits, world } = admission;
        let needs = permits.iter().flat_map(Permit::needs).collect();
        let (ended, job) = match ended {
            Ended::Ordered(mut order) => {
                order.operation = Some(case.operation.clone());
                // Заказывали для того проекта, при котором действие начали, а сейчас мог открыться другой.
                name_inputs(&mut order, world);
                match self.hub.order_permitted_job(link, permits, *order, now) {
                    Ok(job) => {
                        let output = Arc::new(json!({ "job": job.0 }));
                        let kept = Kept::done(Arc::clone(&output));
                        (Ended::Done(output, kept), Some(job))
                    }
                    Err(refusal) => (Ended::refused(refusal), None),
                }
            }
            other => (other, None),
        };
        let (done, kept) = match ended {
            Ended::Done(output, kept) => {
                record::acted(link.client(), &case.operation);
                let body = EventBody::Acted {
                    action: action.action.clone(),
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
            Ended::Ordered(_) => return Err(Halt::Told(super::typed::unexpected())),
        };
        // Действие могло открыть другой проект: ответ о нём помнит уже он.
        if let Some(memo) = self.memo_of(case) {
            self.hub.remember(link, &memo, kept.on(needs), now);
        }
        done
    }

    fn lend(
        &mut self,
        link: Link,
        (need, world): (&Need, u64),
        supply: Supply,
        now: Now,
    ) -> Result<Lease, Refusal> {
        let Supply { offer, resource } = supply;
        // Кадр прежнего проекта новому не принадлежит, а убранной ветки — никому.
        let checked = self.check_world(world);
        let checked = checked.and_then(|()| match need.variant {
            Some(variant) => self.branch(variant).map(drop),
            None => Ok(()),
        });
        let lent = checked.and_then(|()| self.hub.lend(link, need, offer, now));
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

impl Session {
    pub(super) fn act(&self, case: &Case, action: &Action) -> Result<Arc<Value>, Halted> {
        let id = action.action.as_str();
        if super::variants::is_own_action(id) {
            return self.act_on_variants(case, action);
        }
        let known = self.actions();
        let capability = known.iter().find(|own| own.id == id);
        let rights = capability.map(|own| own.rights.as_slice());
        let site = self.within(|inside, now| {
            let rights = rights.unwrap_or_default().iter().copied();
            let variant = inside.chosen_by(case.link);
            let site = inside.look_first(case, variant, &[], rights, now)?;
            inside.check_event(action.seen)?;
            Ok::<_, Halted>(site)
        })?;
        if id == CANCEL_JOB {
            return self.cancel_by_action(case, action);
        }
        let Some(capability) = capability else {
            // Программе без действий назвать нечего вовсе, и это не ошибка в имени.
            let refusal = if known.is_empty() {
                not_available(reasons::ACTION_NOT_AVAILABLE)
            } else {
                Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
            };
            return Err(refusal.with("action", id).into());
        };
        let port = &self.0.ports.actions;
        shielded(|| port.ready(id))??;
        let more = shielded(|| port.access(id, &action.input))??;
        let rights = capability.rights.iter();
        let mut demands =
            self.demands_of(site, rights.map(|right| Access::from(*right)).chain(more))?;
        // Право на файл без имени файла ничего не разрешает: названо и оно, и сам файл — хватит второго.
        let named: Vec<_> = demands.files.iter().map(|file| file.right).collect();
        demands
            .needs
            .retain(|need| need.path.is_some() || !named.contains(&need.right));
        let admission = self.within(|inside, now| inside.begin_action(case, &demands, now))?;
        let asked = Asked {
            client: case.link.client(),
            operation: case.operation.clone(),
            files: demands.files,
        };
        let acted = shielded(|| port.perform(&asked, id, &action.input));
        // Что успело выполниться до падения, не знает никто. Повторять такое само собой нельзя.
        let acted = acted.unwrap_or_else(|_| {
            Err(Refusal::new(RefusalCode::OutcomeUnknown).because(reasons::ACTION_CRASHED))
        });
        let ended = Ended::of(acted);
        self.within(|inside, now| inside.end_action(case, action, (admission, ended), now))
    }

    fn cancel_by_action(&self, case: &Case, action: &Action) -> Result<Arc<Value>, Halted> {
        let job = action.input.get("job").and_then(Value::as_u64);
        let job = job.ok_or_else(|| Refusal::new(RefusalCode::Malformed).in_field("job"))?;
        self.within(|inside, now| {
            let admission = inside.begin_action(case, &Demands::default(), now)?;
            let cancelled = inside.hub.cancel_job(case.link, JobId(job), now);
            let ended = Ended::of(cancelled.map(|()| Acted::Done(Value::Null)));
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
        let need = Need::new(right).in_variant(place.variant);
        // Рисовать кадр ради того, кому его не отдадут, незачем.
        let world = self.within(|inside, now| {
            let needs = std::slice::from_ref(&need);
            inside.hub.foresee_all(link, needs, now)?;
            inside.branch(place.variant)?;
            Ok::<_, Refusal>(inside.world.number)
        })?;
        let mut supply = shielded(|| port.supply(link.client(), resource, input, place))??;
        // Из какой ветки ресурс, решает просьба: на неё и давали право.
        supply.offer.variant = place.variant;
        self.within(|inside, now| inside.lend(link, (&need, world), supply, now))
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
}
