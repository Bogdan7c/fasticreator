//! Файл проекта и чужие программы: место файла у всех одно, правят проект все, а открыть другой они просят окно.
use super::{LostFiles, SaveFlow, WindowController};
use crate::{
    project_file::LostFile,
    saving::{SaveEvent, SaveReason},
    session::project::{Next, ProjectFile, has_nothing_to_lose},
};
use kernel::Parting;

impl SaveFlow {
    /// Чужая программа записала проект в другой файл: дальше он живёт там, и человеку об этом говорят.
    pub(super) fn follow_home(
        &mut self,
        controller: &WindowController,
        events: &mut Vec<SaveEvent>,
    ) {
        let path = controller.home().path();
        if path == self.location {
            return;
        }
        self.location.clone_from(&path);
        events.extend(path.map(|path| SaveEvent::Saved {
            path,
            reason: SaveReason::User,
        }));
    }

    /// Появилась ли работа, о которой человек не знал, когда соглашался расстаться с проектом. Его самого держит вопрос или
    /// диалог, а чужая программа в это время правит.
    pub fn has_new_work(&self, controller: &WindowController) -> bool {
        let host = controller.host();
        // Спрашивают ядро, а не последний взгляд окна: правка могла выйти мгновение назад.
        !has_nothing_to_lose(host.file_state()) && self.parted_at != Some(host.parting_with_all())
    }

    /// С чем человек согласился расстаться: с той работой, о которой его спросили, но не со следующей правкой и не с другим проектом.
    pub(super) fn agreed(&self, controller: &WindowController) -> Parting {
        let shown = controller.known_work().project;
        self.parted_at
            .unwrap_or_else(|| Parting::losing_nothing(shown))
    }

    /// Проект, на который пора сменить нынешний. Сменится ли он, решит ядро: пока его читали, могла выйти правка.
    pub fn coming(&self, next: Next, parting: Parting) -> SaveEvent {
        match next {
            Next::File(file) => self.opened(*file, parting),
            Next::New(document) => SaveEvent::ProjectCreated { document, parting },
        }
    }

    pub(super) fn opened(&self, file: ProjectFile, parting: Parting) -> SaveEvent {
        SaveEvent::ProjectOpened {
            path: file.path,
            place: file.place,
            document: Box::new(file.document),
            identity: file.identity,
            view: file.view,
            written_at: file.written_at,
            lost: file.lost,
            parting,
        }
    }

    /// Проект сменился: место нового известно, а всё, что относилось к прежнему, забыто. `lost` — источники, файлы
    /// которых недоступны: библиотека покажет их состояние.
    pub fn is_settled(&mut self, controller: &WindowController, lost: Vec<LostFile>) {
        self.location = controller.home().path();
        self.chosen = None;
        self.late = None;
        self.stuck = None;
        self.to_take = None;
        self.parted_at = None;
        self.dialogs.forget_the_place();
        self.has_refused_to_save = false;
        self.lost = LostFiles::of(lost, controller.stored_document());
    }
}
