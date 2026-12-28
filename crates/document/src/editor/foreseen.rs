//! Посчитанное до выпуска версии.
//!
//! Выпуск стоит под замком, а сравнить и взвесить документы стоит обхода. Поэтому всё, что можно узнать по снимкам, узнают
//! заранее. Это только ускорение: не подошло или не принесли — посчитают на месте, и итог будет тот же.
use super::weights::Measured;
use crate::model::{dispute::Claims, labour, project::Project};
use std::sync::Arc;

/// Что известно о версии до её выпуска.
#[derive(Debug, Clone, Default)]
pub(super) struct Foreseen {
    /// Что она займёт.
    pub(super) claims: Option<Claims>,
    /// Сколько весят перемены, которые лягут в историю и в версии.
    pub(super) measured: Measured,
    pub(super) is_saved: Option<IsSaved>,
}

/// Содержимое файла, с которым сверяют новую версию.
#[derive(Debug, Clone)]
pub(super) struct Saved(pub(super) Arc<Project>);

/// Лежит ли версия в файле. Верно, пока в файле всё то же.
#[derive(Debug, Clone)]
pub(super) struct IsSaved {
    in_file: Arc<Project>,
    is_same: bool,
}

impl Saved {
    pub(super) fn compare(&self, document: &Project) -> IsSaved {
        labour::note();
        IsSaved {
            in_file: Arc::clone(&self.0),
            is_same: document == self.0.as_ref(),
        }
    }
}

impl IsSaved {
    /// `None` — в файле с тех пор другое.
    pub(super) fn about(&self, in_file: &Arc<Project>) -> Option<bool> {
        Arc::ptr_eq(&self.in_file, in_file).then_some(self.is_same)
    }
}
