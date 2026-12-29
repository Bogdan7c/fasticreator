//! О ветках какого проекта говорит выдача.
//!
//! Номера веток в каждом проекте свои, и право на вторую ветку одного открыло бы в другом чужую работу. Поэтому рядом с номерами лежит
//! имя проекта. Главная — исключение: она есть у всякого, и право на неё действует везде.
use protocol::{Decision, Grant, ProjectId, VariantId};
use std::sync::Arc;

/// Имена, под которыми открытый проект знала эта сессия: нынешнее последним. Имя меняет запись копией в другой файл, а ветки остаются те
/// же самые, и права на них — тоже.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names(Arc<[ProjectId]>);

impl Names {
    pub fn of(project: ProjectId) -> Self {
        Self(Arc::new([project]))
    }

    #[must_use]
    pub fn and(&self, project: ProjectId) -> Self {
        Self(self.0.iter().cloned().chain([project]).collect())
    }

    /// Говорит ли выдача об этой ветке этого проекта.
    pub(super) fn are_meant_by(&self, grant: &Grant, variant: VariantId) -> bool {
        let is_named = grant.scope.variants.contains(&variant);
        let is_here = || match &grant.scope.project {
            Some(project) => self.0.contains(project),
            // Чья это ветка, неизвестно. Открыть такая выдача ничего не может, а запрет и вопрос без имени безопаснее соблюсти.
            None => grant.decision != Decision::Allow,
        };
        is_named && (variant == VariantId::MAIN || is_here())
    }

    /// Говорит ли она хоть о чём-то в этом проекте.
    pub(super) fn are_meant_somewhere_by(&self, grant: &Grant) -> bool {
        let named = &grant.scope.variants;
        named.is_empty() || named.iter().any(|own| self.are_meant_by(grant, *own))
    }

    /// Дописывает выдаче, что ветки в ней — отсюда. Названного раньше не меняет.
    pub fn sign(&self, grant: &mut Grant) {
        let names_a_branch = |own: &VariantId| *own != VariantId::MAIN;
        if grant.scope.project.is_none() && grant.scope.variants.iter().any(names_a_branch) {
            grant.scope.project = self.0.last().cloned();
        }
    }
}
