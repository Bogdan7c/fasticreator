//! Файл проекта и чужие программы: место файла у всех одно, а открыть другой проект они просят окно.
use super::{SaveFlow, WindowController};
use crate::{
    model::project::Project,
    saving::{SaveEvent, SaveReason},
    session::project::{Next, ProjectFile, ProjectHome, has_nothing_to_lose},
};

impl SaveFlow {
    /// Делит место файла с остальной программой.
    pub fn at_home(mut self, home: ProjectHome) -> Self {
        self.home = home;
        self
    }

    #[cfg(test)]
    pub fn home(&self) -> ProjectHome {
        self.home.clone()
    }

    /// Чужая программа записала проект в другой файл: дальше он живёт там, и человеку об этом говорят.
    pub(super) fn follow_home(&mut self, events: &mut Vec<SaveEvent>) {
        let path = self.home.path();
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

    /// Проект, на который меняют нынешний. Терять в нынешнем уже нечего, или это разрешили.
    pub fn accept(&mut self, next: Next, events: &mut Vec<SaveEvent>) {
        match next {
            Next::File(file) => self.take_in(*file, events),
            Next::New(document) => self.start_with(document, events),
        }
    }

    /// Файл прочитан: приложение заменит документ целиком.
    pub(super) fn take_in(&mut self, file: ProjectFile, events: &mut Vec<SaveEvent>) {
        self.location = Some(file.path.clone());
        self.home.settle(Some((file.path.clone(), file.view)));
        // Запоминаем недоступные источники: библиотека покажет их состояние.
        self.unresolved.clone_from(&file.unresolved);
        events.push(SaveEvent::ProjectOpened {
            path: file.path,
            document: Box::new(file.document),
            identity: file.identity,
            view: file.view,
            written_at: file.written_at,
            unresolved: file.unresolved,
        });
    }

    /// У нового проекта нет ни прежнего файла, ни недоступных источников.
    pub(super) fn start_with(&mut self, document: Box<Project>, events: &mut Vec<SaveEvent>) {
        self.location = None;
        self.home.settle(None);
        self.unresolved.clear();
        events.push(SaveEvent::ProjectCreated { document });
    }
}
