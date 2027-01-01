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
}

impl Default for Lineage {
    fn default() -> Self {
        Self::after(WorkMarks::none())
    }
}

impl Lineage {
    /// Каждое открытие — новое, даже если открыли тот же файл: от прежнего места работа могла пойти в две стороны.
    pub fn after(former: WorkMarks) -> Self {
        let opening = Opening::new(SystemIdentities.fresh());
        Self { opening, former }
    }

    /// Отметки записи, в которую вошло всё до этого мига.
    pub fn until(&self, at: Moment) -> WorkMarks {
        self.former.continued(WorkMark {
            opening: self.opening,
            work: at.work.0,
            choices: at.choices,
        })
    }
}
