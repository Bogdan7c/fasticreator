//! От какой работы пошла нынешняя. По этим отметкам следующий запуск поймёт, что из лежащего на диске новее.
use crate::{
    identity::SystemIdentities,
    model::identity::IdentitySource as _,
    project_file::{Opening, WorkMark, WorkMarks},
};
use kernel::Moment;

/// Чья это работа: чем её отмечают в файлах и копиях.
#[derive(Debug, Clone)]
pub(super) struct Lineage {
    /// Это открытие проекта.
    opening: Opening,
    /// Что уже лежало в файле или в копии, с которых его открыли.
    former: WorkMarks,
    /// Место, в котором всё ещё как в файле. Узнают его, когда об отметках спросят впервые. Внутри `None` — к тому мигу работу уже поменяли.
    began: Option<Option<Moment>>,
}

impl Default for Lineage {
    fn default() -> Self {
        Self::after(WorkMarks::none())
    }
}

impl Lineage {
    /// Каждое открытие — новое, даже если открыли тот же файл: от прежнего места работа могла пойти в две стороны.
    pub fn after(former: WorkMarks) -> Self {
        Self {
            opening: Opening::new(SystemIdentities.fresh()),
            former,
            began: None,
        }
    }

    /// Отметки записи, в которую вошло всё до этого мига. Не поменяли ничего — они прежние, и файл того же проекта остаётся байт в байт таким же.
    /// `is_as_in_file` — то же ли в проекте, что и в его файле: спрашивают не больше одного раза.
    pub fn until(&mut self, at: Moment, is_as_in_file: impl FnOnce() -> bool) -> WorkMarks {
        let began = self
            .began
            .get_or_insert_with(|| is_as_in_file().then_some(at));
        if *began == Some(at) {
            return self.former.clone();
        }
        self.former.continued(WorkMark {
            opening: self.opening,
            work: at.work.0,
            choices: at.choices,
        })
    }
}
