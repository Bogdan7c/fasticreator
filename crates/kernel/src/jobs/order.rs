//! Заказ работы: что считать, для какой версии документа и что делать с готовым.
use super::Errand;
use crate::reasons;
use protocol::{
    InputVersions, JobId, JobInput, JobLimits, OperationId, Priority, Refusal, RefusalCode, Value,
};
use serde_json::Map;

/// Имя, под которым среди версий входа работы лежит номер проекта. Есть оно только у той, что считает для документа.
pub(crate) const PROJECT_INPUT: &str = "project";

/// Что делать с работой, когда заказчик отключился.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WhenClientLeaves {
    #[default]
    Stop,
    /// Доделать: экспорт, поставленный на ночь. Отзыв права остановит и её.
    Finish,
}

/// Входы работы к её концу.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Inputs<'a> {
    Now(&'a InputVersions),
    /// Документа, для которого считали, больше нет.
    Gone,
}

impl Inputs<'_> {
    pub fn are_still(self, ordered: &InputVersions) -> bool {
        let Self::Now(current) = self else {
            return false;
        };
        let project = ordered.get(PROJECT_INPUT);
        let is_same_project = project.is_none_or(|own| current.get(PROJECT_INPUT) == Some(own));
        is_same_project && are_same_inputs(ordered, current)
    }
}

/// Те ли это входы, проект не в счёт. Появился такой, которого при заказе не было, — это тоже перемена: считали без него.
pub(super) fn are_same_inputs(ordered: &InputVersions, current: &InputVersions) -> bool {
    let own = |(name, _): &(&String, &u64)| name.as_str() != PROJECT_INPUT;
    ordered.iter().filter(own).eq(current.iter().filter(own))
}

/// Чьим остаётся результат, когда проект меняют на другой.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultIs {
    /// Проекта, для которого считали: другому он не нужен.
    #[default]
    ForItsProject,
    /// Сам по себе: видео записано в файл, какой бы проект ни был открыт теперь. Это уже случилось, и просьба остановиться,
    /// которая пришла следом, случившегося не отменяет.
    OnItsOwn,
}

#[derive(Clone, Debug, PartialEq)]
pub struct JobOrder {
    /// Семантическое имя: «media.probe», «export.video».
    pub kind: String,
    pub priority: Priority,
    /// Для какой версии документа считают.
    pub input: Option<JobInput>,
    /// Всё, от чего зависит результат. К концу работы хоть что-то стало другим, пропало или прибавилось — результат не принимается.
    pub versions: InputVersions,
    /// Без чего эту работу не начинать.
    pub after: Vec<JobId>,
    pub limits: JobLimits,
    pub can_cancel: bool,
    pub when_client_leaves: WhenClientLeaves,
    pub operation: Option<OperationId>,
    pub result: ResultIs,
    /// Всё, что нужно исполнителю сверх имени работы. Ядро не смотрит, что это.
    pub errand: Option<Errand>,
    /// Что заказчику надо знать сразу, до первого шага: лицензия того, что скачают. Уходит в ответе вместе с номером работы.
    pub answer: Map<String, Value>,
}

impl JobOrder {
    /// Работа без пределов и зависимостей, которую можно отменить.
    pub fn new(kind: impl Into<String>, priority: Priority) -> Self {
        Self {
            kind: kind.into(),
            priority,
            input: None,
            versions: InputVersions::new(),
            after: Vec::new(),
            limits: JobLimits::default(),
            can_cancel: true,
            when_client_leaves: WhenClientLeaves::default(),
            operation: None,
            result: ResultIs::default(),
            errand: None,
            answer: Map::new(),
        }
    }
}

/// Заказ из нескольких работ: заведут либо все, либо ни одной.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JobSeries {
    pub jobs: Vec<InSeries>,
    /// Что заказчику надо знать сразу. Уходит в ответе вместе с номерами работ, поэтому у самих работ ответа здесь нет.
    pub answer: Map<String, Value>,
}

/// Одна работа такого заказа.
#[derive(Clone, Debug, PartialEq)]
pub struct InSeries {
    pub order: JobOrder,
    /// Каких работ того же заказа ей дождаться: места в списке, считая с нуля. Номеров в миг заказа ещё нет. Называть можно только стоящих раньше, поэтому
    /// круга не бывает.
    pub after: Vec<usize>,
}

impl JobSeries {
    /// Работы, которые друг друга не ждут.
    pub fn of(jobs: impl IntoIterator<Item = JobOrder>) -> Self {
        let jobs = jobs.into_iter().map(|order| InSeries {
            order,
            after: Vec::new(),
        });
        Self {
            jobs: jobs.collect(),
            answer: Map::new(),
        }
    }

    /// Годится ли заказ сам по себе, что бы ни стояло в очереди.
    pub(crate) fn check(&self, most: usize) -> Result<(), Refusal> {
        if self.jobs.len() > most {
            return Err(Refusal::new(RefusalCode::OutOfRange)
                .because(reasons::JOB_SERIES_TOO_LONG)
                .with("most", most)
                .with("got", self.jobs.len()));
        }
        let mut jobs = self.jobs.iter().enumerate();
        let is_backward = jobs.all(|(own, job)| job.after.iter().all(|earlier| *earlier < own));
        if is_backward {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Malformed).because(reasons::JOB_WAITS_FOR_LATER))
    }
}
