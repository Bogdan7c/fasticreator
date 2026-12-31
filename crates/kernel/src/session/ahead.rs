//! Работы, которые программа заводит сама: никто не просил, а готовое понадобится.
//!
//! Чего не хватает, решает служба, и решает заново после каждой перемены. Здесь то, что ей для этого нужно: звонок о переменах, снимок всего открытого и
//! свои работы, до которых клиентам дела нет.
use super::{Host, ProjectTurn, host::name_inputs, reads::Frozen};
use crate::{
    bell::Ear,
    jobs::{JobOrder, OwnJob},
};
use document::model::knowledge::Question;
use protocol::{JobId, Refusal, VariantId};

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
    /// тоже.
    pub fn order_job_about(
        &self,
        project: ProjectTurn,
        mut order: JobOrder,
    ) -> Result<OwnJob, Refusal> {
        self.0.within(|inside, now| {
            inside.check_world(project.0)?;
            // Снимок сняли, а ветку с тех пор могли и убрать.
            if let Some(input) = order.input {
                inside.branch(input.variant)?;
            }
            name_inputs(&mut order, inside.world.number);
            inside.hub.order_ahead(order, now)
        })
    }

    /// Программе её работа больше не нужна. Заказанной клиентом это не касается, а кончившейся останавливаться незачем.
    pub fn recall_job(&self, job: JobId) {
        self.0
            .within(|inside, now| inside.hub.recall_own_job(job, now));
    }
}
