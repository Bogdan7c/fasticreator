//! Место рядом с проектом глазами служб физики: чьё оно сейчас и на что ссылается сам проект.
//!
//! Папкой владеет тот, кто держит право писать файл проекта. Второе окно с тем же проектом ни кладёт в неё, ни удаляет: иначе два окна убирали бы друг за другом нужное.
use crate::{editor::PastWork, model::project::Project};
use kernel::{ProjectTurn, reasons};
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    any::Any,
    path::{Path, PathBuf},
};

/// Право на это место. Пока ответ жив, файл проекта за нами, и другое окно туда не пишет.
pub struct Hold {
    pub folder: PathBuf,
    /// Который это проект по счёту.
    pub project: ProjectTurn,
    /// Замков на этом диске может и не быть: тогда другое окно ничем не удержать, и без просьбы человека здесь ничего не удаляют.
    pub is_exclusive: bool,
    _right: Box<dyn Any + Send>,
}

impl Hold {
    /// `right` держат, пока жив ответ, и больше ничего с ним не делают.
    pub fn new(
        folder: PathBuf,
        project: ProjectTurn,
        is_exclusive: bool,
        right: impl Any + Send,
    ) -> Self {
        Self {
            folder,
            project,
            is_exclusive,
            _right: Box::new(right),
        }
    }
}

/// Документы, которым файлы рядом могут быть нужны.
pub struct Documents {
    pub project: ProjectTurn,
    /// Ветки, какими они лежат в файле и какие они сейчас.
    pub variants: Vec<(VariantId, Project)>,
    /// Всё, к чему ещё можно вернуться отменой или повтором.
    pub past: Vec<PastWork>,
}

pub trait Homestead: Send + Sync {
    /// Берут право ненадолго, на само дело: пока пишут минутами, проект вправе переехать. Отказ — проект ещё не записан или писать его сейчас не нам.
    fn hold(&self) -> Result<Hold, Refusal>;

    /// `None` — сессии уже нет.
    fn documents(&self) -> Option<Documents>;

    /// Всё, что лежало в этой папке, теперь рядом с проектом. В файле её больше не помнят.
    fn has_arrived(&self, from: &Path);
}

/// Документ, пока на него смотрит уборка.
pub(super) struct Seen(pub Project);

impl AsRef<Project> for Seen {
    fn as_ref(&self) -> &Project {
        &self.0
    }
}

impl Documents {
    /// Все документы по одному, нужные чаще — раньше: до прошлого дело доходит, только если в настоящем файл не нашёлся.
    pub(super) fn all(self) -> impl Iterator<Item = Seen> {
        let now = self
            .variants
            .into_iter()
            .map(|(_, document)| Seen(document));
        let past = self.past.into_iter();
        now.chain(past.flat_map(|work| [Seen(work.before().clone()), Seen(work.after().clone())]))
    }
}

/// Проекта у программы нет.
pub struct NoHome;

impl Homestead for NoHome {
    fn hold(&self) -> Result<Hold, Refusal> {
        Err(Refusal::new(RefusalCode::Unavailable).because(reasons::PROJECT_NOT_NAMED))
    }

    fn documents(&self) -> Option<Documents> {
        None
    }

    fn has_arrived(&self, _: &Path) {}
}
