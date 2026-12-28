//! Другой проект вместо текущего.
use super::EditorController;
use crate::{
    editor::{
        history::History,
        outcome::DocumentRevision,
        savepoint::{DocumentOrigin, SavePoint},
        versions::Versions,
        weights::Memory,
    },
    model::{identity::ProjectIdentity, knowledge::Knowledge, project::Project},
};

/// Проект, готовый встать на место открытого. Всё долгое — уборка, связи, снимок для сохранности — уже сделано, поэтому сама
/// замена стоит нескольких присваиваний.
#[derive(Debug)]
pub struct Opening {
    document: Project,
    savepoint: SavePoint,
}

/// Прежний проект со всей историей. Выбрасывать его лучше там, где это никого не задержит.
#[derive(Debug)]
#[must_use = "прежний проект освобождают вне замка"]
pub struct Former {
    _project: Project,
    _history: History,
    _versions: Versions,
    _savepoint: SavePoint,
    _memory: Memory,
    _knowledge: Knowledge,
}

impl Opening {
    /// Готовит документ. `identity` — кто этот проект: личность из файла или новая.
    pub fn of(
        document: Project,
        origin: DocumentOrigin,
        identity: Option<ProjectIdentity>,
    ) -> Self {
        // Уборка — не правка пользователя: точка сохранения ниже берётся уже с чистого документа.
        let document = tidied(document, origin);
        // Контрольная точка относится к новому документу: файл либо есть, либо его нет.
        let mut savepoint = match origin {
            // Новый проект ещё не записывали: файла нет.
            DocumentOrigin::New => SavePoint::new(&document),
            DocumentOrigin::Rescued => SavePoint::rescued(&document),
            // Прочитанный файл: время его записи приходит от файла.
            DocumentOrigin::File { written_at, .. } => SavePoint::from_file(&document, written_at),
        };
        savepoint.set_identity(identity);
        Self {
            document,
            savepoint,
        }
    }
}

/// Приводит в порядок документ, который только что прочитали или собрали.
pub(super) fn tidied(mut document: Project, origin: DocumentOrigin) -> Project {
    document.stand_back();
    // Прежние файлы хранят дорожки, опустевшие после удалений. Спасённая копия — такой же файл.
    if !matches!(origin, DocumentOrigin::New) {
        document.remove_all_empty_tracks();
    }
    document.adopt_numbers();
    document.tie_together(&Knowledge::default());
    document
}

impl EditorController {
    // Открываем другой документ вместо текущего: так работают New и Open проекта.
    // Открытый жест при этом прекращается, а история начинается заново: она принадлежит проекту.
    // Время записи приходит от файла; у нового проекта файла нет.
    pub fn replace_document(
        &mut self,
        // Документ, который становится живым.
        document: Project,
        // Откуда документ пришёл: у нового проекта файла нет.
        origin: DocumentOrigin,
    ) -> DocumentRevision {
        let known = match origin {
            DocumentOrigin::File { identity, .. } => identity,
            DocumentOrigin::New | DocumentOrigin::Rescued => None,
        };
        let identity = known.or_else(|| self.fresh_identity().map(ProjectIdentity::new));
        drop(self.open(Opening::of(document, origin, identity)));
        self.finish_chores();
        // Возвращаем ревизию, на которой стоит открытый документ.
        self.revision
    }

    /// Ставит готовый проект на место открытого.
    pub fn open(&mut self, opening: Opening) -> Former {
        let Opening {
            document,
            savepoint,
        } = opening;
        // Дела, которые взяли у прежнего проекта и ещё не вернули, к новому не относятся.
        self.opened = self.opened.next();
        // Жесты относились к прежнему проекту и не переносятся на новый.
        self.gestures.clear();
        self.typing.clear();
        let savepoint = savepoint.numbered_after(&self.savepoint);
        // Ревизия растёт, а не начинается сначала: превью не примет снимок старого проекта за новый.
        self.revision = self.revisions.next();
        let is_shared = self.versions.is_kept();
        let mut versions = Versions::new(&document, self.revision);
        if is_shared {
            versions.keep();
        }
        // История нового проекта начинается с его собственного состояния.
        let history = History::unweighed(&document, self.history.limits());
        // Номера материалов в другом проекте свои: прежние ответы к нему не относятся.
        let knowledge = self.knowledge.for_another_project();
        Former {
            _project: std::mem::replace(&mut self.confirmed, document),
            _history: std::mem::replace(&mut self.history, history),
            _versions: std::mem::replace(&mut self.versions, versions),
            _savepoint: std::mem::replace(&mut self.savepoint, savepoint),
            _memory: std::mem::take(&mut self.memory),
            _knowledge: std::mem::replace(&mut self.knowledge, knowledge),
        }
    }
}
