//! Работы, которые программа заводит сама: никто не просил, а готовое понадобится.
//!
//! Чего не хватает, решает служба, и решает заново после каждой перемены. Здесь то, что ей для этого нужно: звонок о переменах, снимок всего открытого и
//! свои работы, до которых клиентам дела нет.
use super::{Host, ProjectTurn, host::name_inputs, reads::Frozen};
use crate::{bell::Ear, jobs::JobOrder};
use document::model::knowledge::Question;
use protocol::{JobId, JobState, Refusal, VariantId};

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
    /// любая работа: руки освободились.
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

    /// Заводит работу по снимку этого проекта. Открыли другой — отказ: номера в нём свои, и чужая работа не нашла бы в нём своего.
    pub fn order_job_about(
        &self,
        project: ProjectTurn,
        mut order: JobOrder,
    ) -> Result<JobId, Refusal> {
        self.0.within(|inside, now| {
            inside.check_world(project.0)?;
            name_inputs(&mut order, inside.world.number);
            inside.hub.order_own_job(order, now)
        })
    }

    /// Программе её работа больше не нужна. Заказанной клиентом это не касается, а кончившейся останавливаться незачем.
    pub fn recall_job(&self, job: JobId) {
        self.0
            .within(|inside, now| inside.hub.recall_own_job(job, now));
    }

    /// Что с этой работой. `None` — чем она кончилась, уже забыли.
    pub fn job_state(&self, job: JobId) -> Option<JobState> {
        self.0.within(|inside, now| inside.hub.job_state(job, now))
    }
}
