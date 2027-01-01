//! Работы, которые программа заводит сама: никто не просил, а готовое понадобится.
//!
//! Чего не хватает, решает служба, и решает заново после каждой перемены. Здесь то, что ей для этого нужно: звонок о переменах, снимок всего открытого и
//! свои работы, до которых клиентам дела нет.
use super::{Host, ProjectTurn, reads::Frozen};
use crate::{
    bell::Ear,
    jobs::{JobOrder, JobRun, OwnJob},
    rights::{Permit, Warrant},
};
use document::model::knowledge::Question;
use protocol::{ClientId, JobId, Refusal, VariantId};

/// Кто заказал работу: хозяин окна останавливает и чужое, программа — только своё.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Requester {
    Owner,
    Program,
}

/// Всё, что открыто, на один миг.
#[derive(Clone, Debug)]
pub struct Everywhere {
    pub project: ProjectTurn,
    /// Ветка, которую показывает окно.
    pub shown: VariantId,
    /// Каждая ветка, главная первой.
    pub documents: Vec<Frozen>,
    /// Ответы, которых прямо сейчас ждут просьбы клиентов: их считают раньше остального.
    pub awaited: Vec<Question>,
}

impl Host {
    /// Будит, когда могло стать другим то, что готовят впрок: документ, ответы служб, настройки, открытый проект, чего ждут клиенты. И когда кончилась
    /// любая работа: руки освободились. Отказали из-за полной очереди — ещё и тогда, когда место в ней появилось.
    pub fn ear_for_followers(&self) -> Ear {
        self.0.within(|inside, _| inside.hub.ear_for_followers())
    }

    pub fn everywhere(&self) -> Everywhere {
        self.0.within(|inside, _| Everywhere {
            project: ProjectTurn(inside.world.number),
            shown: inside.branches.shown(),
            documents: inside.frozen_all(),
            awaited: inside.awaited_questions(),
        })
    }

    /// Заводит работу по снимку этого проекта. Открыли другой — отказ: номера в нём свои, и чужая работа не нашла бы в нём своего. Убрали ветку, о которой просят, —
    /// тоже. `on_behalf` — служба продолжает по прежней просьбе клиента: без его права такую работу не заводят.
    pub fn order_job_about(
        &self,
        project: ProjectTurn,
        mut order: JobOrder,
        on_behalf: Option<&Warrant>,
    ) -> Result<OwnJob, Refusal> {
        self.0.within(|inside, now| {
            inside.check_world(project.0)?;
            // Снимок сняли, а ветку с тех пор могли и убрать.
            if let Some(input) = order.input {
                inside.branch(input.variant)?;
            }
            order.belong_to(project)?;
            match on_behalf {
                Some(warrant) => inside.hub.order_ahead_for(order, warrant, now),
                None => inside.hub.order_ahead(order, now),
            }
        })
    }

    /// Разрешение, на котором идёт эта работа: им продолжают дело, начатое по просьбе клиента. `None` — права под ней уже нет.
    pub fn warrant_of(&self, run: &JobRun) -> Option<Warrant> {
        self.0.within(|inside, now| inside.hub.warrant_of(run, now))
    }

    /// Разрешение на праве уже принятого действия ([`Asked::permit`](super::Asked)): им держится то, что идёт и после ответа клиенту. Отказ — права к этому мигу нет.
    pub fn warrant_on(&self, permit: &Permit) -> Result<Warrant, Refusal> {
        self.0
            .within(|inside, now| inside.hub.warrant_on(permit.clone(), now))
    }

    /// Чем кончилось разрешение дела: право отобрали или вышел срок. `None` — оно в силе.
    pub fn lapse_of(&self, warrant: &Warrant) -> Option<Refusal> {
        self.0
            .within(|inside, now| inside.hub.lapse_of(warrant, now))
    }

    /// Кто заказал эту работу и владелец ли он. `None` — служба взялась сама.
    pub fn customer_of(&self, run: &JobRun) -> Option<(ClientId, Requester)> {
        self.0.within(|inside, _| {
            let client = inside.hub.customer_of(run)?;
            let link = inside.hub.link_of(client).ok()?;
            let is_owner = inside.is_owner(link);
            let requester = if is_owner {
                Requester::Owner
            } else {
                Requester::Program
            };
            Some((client, requester))
        })
    }

    /// Программе её работа больше не нужна. Заказанной клиентом это не касается, а кончившейся останавливаться незачем.
    pub fn recall_job(&self, job: JobId) {
        self.0
            .within(|inside, now| inside.hub.recall_own_job(job, now));
    }
}
