//! Место рядом с проектом глазами служб физики: чьё оно сейчас и на что ссылается сам проект.
//!
//! Папкой владеет тот, кто держит право писать файл проекта. Второе окно с тем же проектом ни кладёт в неё, ни удаляет: иначе два окна убирали бы друг за другом нужное.
use crate::{editor::PastWork, model::project::Project};
use kernel::{ProjectTurn, reasons};
use protocol::{Refusal, RefusalCode, VariantId};
use std::{
    any::Any,
    hash::{DefaultHasher, Hash, Hasher as _},
    path::{Path, PathBuf},
};

/// Право на это место. Пока ответ жив, файл проекта и папка рядом с ним за нами: другое окно, хотя бы и с соседним проектом, ничего туда не кладёт и ничего оттуда не убирает.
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
    /// Ветки, какими они лежат в файле и какие они сейчас.
    pub variants: Vec<(VariantId, Project)>,
    /// Всё, к чему ещё можно вернуться отменой или повтором.
    pub past: Vec<PastWork>,
    /// Чужая работа, у которой эта папка общая с нашей.
    pub neighbours: Vec<Neighbour>,
    /// Каким всё это было, когда начали смотреть.
    pub evidence: Evidence,
}

/// Приметы всего, по чему решают, чьи это файлы: работы проекта, его файла и соседей. Стали другими — решают заново.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Evidence(u64);

impl Evidence {
    pub fn of(seen: &impl Hash) -> Self {
        let mut print = DefaultHasher::new();
        seen.hash(&mut print);
        Self(print.finish())
    }
}

/// Почему не узнать, кому нужны файлы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoDocuments {
    /// Сессии уже нет.
    Gone,
    /// Проект тем временем сохранили в другом месте. По новому о прежней папке не судят: соседи у неё свои.
    Moved,
}

/// Чужая работа, физика которой лежит в той же папке: проект, который назван так же, как наш, и отличается одним расширением («Trip.fcut» рядом с «Trip.fcreator», а папка у обоих — «Trip Physics»),
/// или то, что записало в наш же файл другое окно.
pub struct Neighbour {
    /// Имя его файла.
    pub name: String,
    /// Все его ветки. `None` — файл не прочитался, и что ему нужно, не узнать.
    pub documents: Option<Vec<Project>>,
    /// Он открыт в другом окне: закрепить физику там могли, а сохранить проект ещё нет.
    pub is_open_elsewhere: bool,
}

impl Neighbour {
    /// Может ли ему быть нужно и то, о чём в прочитанном не сказано.
    pub(super) const fn may_need_more(&self) -> bool {
        self.documents.is_none() || self.is_open_elsewhere
    }
}

pub trait Homestead: Send + Sync {
    /// Папка рядом с проектом. Диска не касается. `None` — проект ещё не записан.
    fn folder(&self) -> Option<PathBuf>;

    /// Берут право ненадолго, на само дело: пока пишут минутами, проект вправе переехать. Отказ — проект ещё не записан или писать его сейчас не нам.
    fn hold(&self) -> Result<Hold, Refusal>;

    /// Кому могут быть нужны файлы этой папки.
    fn documents(&self, held: &Hold) -> Result<Documents, NoDocuments>;

    /// Всё ли осталось, каким было, когда решали. Спрашивают перед каждым удалением: между решением и делом соседа могли открыть, а монтаж — поправить.
    fn is_as_seen(&self, held: &Hold, evidence: Evidence) -> bool;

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
    /// Есть ли рядом проект, о котором известно не всё. Пока он есть, без просьбы человека не убирают ничего.
    pub(super) fn has_unclear_neighbour(&self) -> bool {
        self.neighbours.iter().any(Neighbour::may_need_more)
    }

    /// Все документы по одному, нужные чаще — раньше: до прошлого дело доходит, только если в настоящем файл не нашёлся.
    pub(super) fn all(self) -> impl Iterator<Item = Seen> {
        let beside = self.neighbours.into_iter();
        let beside = beside.flat_map(|own| own.documents.unwrap_or_default().into_iter().map(Seen));
        let now = self
            .variants
            .into_iter()
            .map(|(_, document)| Seen(document));
        let past = self.past.into_iter();
        let past = past.flat_map(|work| [Seen(work.before().clone()), Seen(work.after().clone())]);
        now.chain(beside).chain(past)
    }
}

/// Проекта у программы нет.
pub struct NoHome;

impl Homestead for NoHome {
    fn folder(&self) -> Option<PathBuf> {
        None
    }

    fn hold(&self) -> Result<Hold, Refusal> {
        Err(Refusal::new(RefusalCode::Unavailable).because(reasons::PROJECT_NOT_NAMED))
    }

    fn documents(&self, _: &Hold) -> Result<Documents, NoDocuments> {
        Err(NoDocuments::Gone)
    }

    fn is_as_seen(&self, _: &Hold, _: Evidence) -> bool {
        false
    }

    fn has_arrived(&self, _: &Path) {}
}
