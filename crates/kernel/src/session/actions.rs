//! Действия вне документа и ресурсы на время. Делает их программа, а права, повторы и работы ведёт сессия.
use super::{
    Session,
    host::name_inputs,
    lock::shielded,
    package::{Halt, Name},
    ports::{Acted, Asked},
    state::Inside,
};
use crate::{
    clients::Link,
    operations::{Operation, Reply},
    reasons,
    rights::{Because, Need, Permit},
    time::Now,
};
use protocol::{
    Action, Capability, CapabilityKind, HistoryEffect, JobId, Lease, Place, Refusal, RefusalCode,
    Right, Value,
};
use serde_json::json;
use std::sync::Arc;

/// Отменить работу: единственное действие, которое сессия делает сама. Реестр работ у неё.
const CANCEL_JOB: &str = "job.cancel";

/// Действия самой сессии.
pub(super) fn own_actions() -> Vec<Capability> {
    vec![Capability {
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
    }]
}

/// Действию разрешили начаться.
struct Admission {
    permits: Vec<Permit>,
    /// При каком проекте.
    world: u64,
}

impl Inside {
    /// Чего клиенту не хватает для этих прав. Ничего не тратит и владельца не спрашивает.
    pub fn lacks(
        &mut self,
        link: Link,
        rights: &[Right],
        now: Now,
    ) -> Result<Option<Refusal>, Refusal> {
        for right in rights {
            let right = match right {
                Right::EditOwnVariant => Right::EditDirectly,
                own => *own,
            };
            let need = Need::new(right).in_variant(super::MAIN);
            let verdict = self.hub.explain(link, &need, now)?;
            // Право ограничено местом, а места ещё не назвали: хватит ли его, скажет сама просьба.
            let is_open = verdict.because == Because::PlaceNotNamed;
            if verdict.decision == protocol::Decision::Deny && !is_open {
                return Ok(Some(verdict.refusal(&need)));
            }
        }
        Ok(None)
    }

    fn begin_action(
        &mut self,
        link: Link,
        action: &Action,
        name: &Name,
        needs: &[Need],
        now: Now,
    ) -> Result<Admission, Halt<()>> {
        let memo = name.memo(self, None);
        // Право на прежний ответ — то же, что на само действие. Действие без прав открыто всем подключённым.
        let need = needs.first().cloned();
        let need = need.unwrap_or_else(|| Need::new(Right::ReadProject));
        self.recall(link, &need, memo.as_ref(), now)?;
        let key = (link.client(), action.operation.clone());
        if self.underway.contains(&key) {
            return Err(Halt::Told(
                Refusal::new(RefusalCode::Busy).because(reasons::OPERATION_UNDERWAY),
            ));
        }
        let permits = self.hub.authorize_all(link, needs, now);
        let permits = permits.map_err(Halt::Told)?;
        self.underway.insert(key);
        Ok(Admission {
            permits,
            world: self.world.number,
        })
    }

    /// Дело сделано, что бы за это время ни случилось с клиентом: ответ запоминают, а вернувшийся его получит.
    fn end_action(
        &mut self,
        link: Link,
        action: &Action,
        name: &Name,
        admission: Admission,
        acted: Result<Acted, Refusal>,
        now: Now,
    ) -> Result<Value, Refusal> {
        self.underway
            .remove(&(link.client(), action.operation.clone()));
        let output = match acted {
            Ok(Acted::Done(output)) => Ok(output),
            Ok(Acted::Ordered(mut order)) => {
                order.operation = Some(action.operation.clone());
                // Заказывали для того проекта, при котором действие начали, а сейчас мог открыться другой.
                name_inputs(&mut order.versions, admission.world);
                let permits = admission.permits;
                let ordered = self.hub.order_permitted_job(link, permits, *order, now);
                ordered.map(|JobId(job)| json!({ "job": job }))
            }
            Err(refusal) => Err(refusal),
        };
        // Действие могло открыть другой проект: ответ о нём помнит уже он.
        let memo: Option<Operation> = name.memo(self, None);
        match &output {
            Ok(output) => {
                if let Some(memo) = memo {
                    let reply = Reply::Done(output.clone());
                    self.hub.remember(link, &memo, reply, now);
                }
            }
            Err(refusal) => {
                self.refuse(link, &action.operation, memo.as_ref(), refusal, now);
            }
        }
        output
    }
}

impl Session {
    pub(super) fn act(&self, link: Link, action: &Action, name: &Name) -> Result<Value, Halt<()>> {
        let id = action.action.as_str();
        if id == CANCEL_JOB {
            return self.cancel_by_action(link, action, name);
        }
        let known = self.actions();
        let Some(capability) = known.iter().find(|own| own.id == id) else {
            // Программе без действий назвать нечего вовсе, и это не ошибка в имени.
            let refusal = if known.is_empty() {
                super::ports::not_available(reasons::ACTION_NOT_AVAILABLE)
            } else {
                Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)
            };
            return Err(Halt::Refused(refusal.with("action", id)));
        };
        let port = &self.0.ports.actions;
        let more = shielded(|| port.access(id, &action.input))??;
        let rights = capability.rights.iter();
        let mut needs: Vec<Need> = Vec::new();
        for access in rights
            .map(|right| operations::Access::from(*right))
            .chain(more)
        {
            let need = self.need_of(access)?;
            let need = need.for_operation(action.operation.clone());
            // Право на файл без имени файла ничего не разрешает: названо и оно, и сам файл — хватит второго.
            needs.retain(|known| known.right != need.right || known.path.is_some());
            needs.push(need);
        }
        let admission =
            self.within(|inside, now| inside.begin_action(link, action, name, &needs, now))?;
        let asked = Asked {
            client: link.client(),
            operation: action.operation.clone(),
        };
        let acted = shielded(|| port.perform(&asked, id, &action.input));
        // Что успело выполниться до падения, не знает никто. Повторять такое само собой нельзя.
        let acted = acted.unwrap_or_else(|_| {
            Err(Refusal::new(RefusalCode::OutcomeUnknown).because(reasons::ACTION_CRASHED))
        });
        self.within(|inside, now| inside.end_action(link, action, name, admission, acted, now))
            .map_err(Halt::Told)
    }

    fn cancel_by_action(
        &self,
        link: Link,
        action: &Action,
        name: &Name,
    ) -> Result<Value, Halt<()>> {
        let job = action.input.get("job").and_then(Value::as_u64);
        let job = job.ok_or_else(|| Refusal::new(RefusalCode::Malformed).in_field("job"))?;
        self.within(|inside, now| {
            let admission = inside.begin_action(link, action, name, &[], now)?;
            let cancelled = inside.hub.cancel_job(link, JobId(job), now);
            let acted = cancelled.map(|()| Acted::Done(Value::Null));
            inside
                .end_action(link, action, name, admission, acted, now)
                .map_err(Halt::Told)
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
        super::check_variant(place.variant)?;
        let port = &self.0.ports.resources;
        let right = shielded(|| port.right(resource))?;
        let need = Need::new(right).in_variant(place.variant);
        // Рисовать кадр ради того, кому его не отдадут, незачем.
        self.within(|inside, now| {
            inside
                .hub
                .foresee_all(link, std::slice::from_ref(&need), now)
        })?;
        let supply = shielded(|| port.supply(link.client(), resource, input, place))??;
        self.within(|inside, now| {
            let lease = inside.hub.lend(link, &need, supply.offer, now)?;
            inside.lent.insert(lease.id, supply.resource);
            Ok(lease)
        })
    }

    /// Сам ресурс под этой арендой: адаптер отдаёт из него байты. Спрашивают перед каждой выдачей — срок мог выйти.
    pub fn resource(
        &self,
        link: Link,
        resource: protocol::ResourceId,
    ) -> Result<Arc<dyn std::any::Any + Send + Sync>, Refusal> {
        self.within(|inside, now| {
            inside.hub.lease(link, resource, now)?;
            let lent = inside.lent.get(&resource).cloned();
            lent.ok_or_else(|| Refusal::new(RefusalCode::NotFound).because(reasons::LEASE_OVER))
        })
    }
}
