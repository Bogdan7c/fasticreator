//! Файл проекта и чужие программы: место файла у всех одно, правят проект все, а открыть другой они просят окно.
use super::{PendingIntent, SaveFlow, WindowController};
use crate::{
    model::ids::MediaId,
    saving::{SaveEvent, SaveReason},
    session::project::{Next, ProjectFile, has_nothing_to_lose},
};
use kernel::MayLose;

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
        !has_nothing_to_lose(host.file_state()) && self.parted_at != Some(host.revision())
    }

    /// Что человек согласился потерять: ту версию, о которой его спросили, но не следующую.
    pub(super) fn agreed_to_lose(&self) -> MayLose {
        self.parted_at.map_or(MayLose::Nothing, MayLose::Version)
    }

    /// Проект, на который пора сменить нынешний. Сменится ли он, решит ядро: пока его читали, могла выйти правка.
    pub fn coming(&self, next: Next, may_lose: MayLose) -> SaveEvent {
        match next {
            Next::File(file) => self.opened(*file, may_lose),
            Next::New(document) => SaveEvent::ProjectCreated { document, may_lose },
        }
    }

    pub(super) fn opened(&self, file: ProjectFile, may_lose: MayLose) -> SaveEvent {
        SaveEvent::ProjectOpened {
            path: file.path,
            document: Box::new(file.document),
            identity: file.identity,
            view: file.view,
            written_at: file.written_at,
            unresolved: file.unresolved,
            may_lose,
        }
    }

    /// Проект сменился: место нового известно, а всё, что относилось к прежнему, забыто. `unresolved` — источники, файлы
    /// которых недоступны: библиотека покажет их состояние.
    pub fn is_settled(&mut self, controller: &WindowController, unresolved: Vec<MediaId>) {
        self.location = controller.home().path();
        self.chosen = None;
        self.write_reason = None;
        self.unresolved = unresolved;
    }

    /// Проект не сменился: в нём появилась работа, о которой человек не знал. Его спрашивают заново.
    pub fn ask_again(&mut self, intent: PendingIntent) {
        self.question = Some(intent);
    }
}
