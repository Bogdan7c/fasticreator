//! Заказ работы: что считать, для какой версии документа и что делать с готовым.
use super::Errand;
use crate::{ProjectTurn, reasons};
use protocol::{
    InputVersions, JobId, JobInput, JobLimits, OperationId, Priority, Refusal, RefusalCode, Value,
};
use serde_json::Map;

/// Под этим именем клиенты видят среди входов работы номер проекта, для которого она считает. Сам номер лежит отдельно ([`JobOrder::project`]), а имя занято: вход
/// заказчика, названный так же, никто не сверил бы.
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
    Now {
        versions: &'a InputVersions,
        /// Какой проект открыт. `None` — никакого: годится только работе, которой до проекта нет дела.
        project: Option<ProjectTurn>,
    },
    /// Документа, для которого считали, больше нет.
    Gone,
}

impl Inputs<'_> {
    /// Те ли это входы, что при заказе. Появился такой, которого тогда не было, — это тоже перемена: считали без него.
    pub fn are_still(self, order: &JobOrder) -> bool {
        let Self::Now { versions, project } = self else {
            return false;
        };
        let is_same_project = order.project.is_none_or(|own| project == Some(own));
        is_same_project && is_same_but_spared(versions, &order.versions)
    }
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

/// С этого начинаются имена входов, которые работа заменит своим: «replaced/path». Они входы, как и остальные: стало другим — результат не примут. А по имени видно, что повторять такую работу
/// саму собой нельзя: она затёрла бы сделанное после просьбы.
pub const REPLACED: &str = "replaced/";

/// Отпечаток того, чего ещё никто не касался: новая дорожка звучит так, как её завели. Появилось оно уже после просьбы — заменить его повтор вправе, решения человека в нём нет.
pub const AS_NEW: u64 = 0;

/// С этого — имена того, что работа сейчас оставит, каким оно есть, а следующая попытка, посчитанная заново, могла бы и заменить: «spared/track:4». Помнят и его: иначе решение, принятое после
/// первой просьбы, сошло бы за исходное. Результат от него не зависит, и перемена в нём работе не мешает.
pub const SPARED: &str = "spared/";

/// Каким при этой просьбе было всё, что работа или её повтор могли бы заменить.
pub fn target_among(versions: &InputVersions) -> InputVersions {
    let own = versions.iter();
    let own = own.filter(|(name, _)| name.starts_with(REPLACED) || name.starts_with(SPARED));
    own.map(|(name, print)| (name.clone(), *print)).collect()
}

/// Те же ли это входы. О том, чего работа не тронет, не спрашивают.
pub(super) fn is_same_but_spared(one: &InputVersions, other: &InputVersions) -> bool {
    let is_read = |own: &(&String, &u64)| !own.0.starts_with(SPARED);
    let (one, other) = (one.iter(), other.iter());
    one.filter(is_read).eq(other.filter(is_read))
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
    /// Для какого по счёту проекта считают. Вписывает это ядро, что бы ни назвал заказчик. `None` — до проекта работе дела нет.
    pub project: Option<ProjectTurn>,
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
    /// Берётся за дело, только если всё, что она заменит, лежит таким же, как при первой просьбе. Отказ называет, что с тех пор стало другим: поправили, убрали или отменили. Чего эта работа
    /// уже не заменяет, о том и спрашивать незачем: затирать там нечего. `first` — [`target_among`] входов первой.
    pub fn check_untouched(&self, first: &InputVersions) -> Result<(), Refusal> {
        let now = self.versions.iter();
        let now = now.filter_map(|(name, print)| Some((name.strip_prefix(REPLACED)?, print)));
        let was = |name: &str| {
            let of = |kind: &str| first.get(&format!("{kind}{name}"));
            of(REPLACED).or_else(|| of(SPARED)).unwrap_or(&AS_NEW)
        };
        let changed = now.filter(|(name, print)| was(name) != *print);
        let changed: Vec<String> = changed.map(|(name, _)| name.to_owned()).collect();
        if changed.is_empty() {
            return Ok(());
        }
        let refusal = Refusal::new(RefusalCode::Conflict).because(reasons::JOB_TARGET_CHANGED);
        Err(refusal.with("changed", changed))
    }

    /// Работа без пределов и зависимостей, которую можно отменить.
    pub fn new(kind: impl Into<String>, priority: Priority) -> Self {
        Self {
            kind: kind.into(),
            priority,
            input: None,
            versions: InputVersions::new(),
            project: None,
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

    /// Вписывает проект, для которого считают. Работа, которая назвала свой документ или версии входов, считает для него: проект — тоже её вход, и результат для
    /// прежнего в новый не ложится.
    pub(crate) fn belong_to(&mut self, project: ProjectTurn) -> Result<(), Refusal> {
        if self.versions.contains_key(PROJECT_INPUT) {
            return Err(Refusal::new(RefusalCode::Malformed)
                .because(reasons::JOB_INPUT_RESERVED)
                .with("input", PROJECT_INPUT));
        }
        let has_inputs = self.input.is_some() || !self.versions.is_empty();
        let is_for_it = has_inputs && self.result == ResultIs::ForItsProject;
        self.project = is_for_it.then_some(project);
        Ok(())
    }

    /// Все входы глазами клиента: и те, что назвал заказчик, и проект.
    pub(super) fn inputs_told(&self) -> InputVersions {
        let mut told = self.versions.clone();
        told.extend(
            self.project
                .map(|project| (PROJECT_INPUT.to_owned(), project.number())),
        );
        told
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

    /// Не слишком ли много работ в одном заказе.
    pub(crate) fn check_length(jobs: usize, most: usize) -> Result<(), Refusal> {
        if jobs <= most {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::OutOfRange)
            .because(reasons::JOB_SERIES_TOO_LONG)
            .with("most", most)
            .with("got", jobs))
    }

    /// Годится ли заказ сам по себе, что бы ни стояло в очереди.
    pub(crate) fn check(&self, most: usize) -> Result<(), Refusal> {
        Self::check_length(self.jobs.len(), most)?;
        let mut jobs = self.jobs.iter().enumerate();
        let is_backward = jobs.all(|(own, job)| job.after.iter().all(|earlier| *earlier < own));
        if is_backward {
            return Ok(());
        }
        Err(Refusal::new(RefusalCode::Malformed).because(reasons::JOB_WAITS_FOR_LATER))
    }
}
