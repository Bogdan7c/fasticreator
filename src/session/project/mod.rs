//! Файл открытого проекта глазами чужой программы: сохранить, сохранить под другим именем, открыть, начать новый.
//!
//! Правила одни для окна и для службы без окна, и лежат они здесь. Пишет файл тот поток, который попросил: свёрнутое окно
//! записи не держит. Меняет открытый проект на другой тот, кто его показывает ([`ReplacesProject`]): у окна к проекту
//! привязано слишком многое, чтобы делать это без него.
mod described;
mod errands;
mod file;
mod home;
#[cfg(test)]
mod tests;
mod writing;

pub use described::Unsaved;
pub use errands::{Errand, Errands};
pub use file::ProjectFile;
pub use home::ProjectHome;
pub use writing::{NotWritten, autosave, write};

use crate::model::{project::Project, settings::ProjectSettings};
use described::{
    EXPORT, IfExists, NEW, NewInput, OPEN, OpenInput, SAVE, SAVE_AS, SaveAsInput, read,
    why_not_read, why_not_written,
};
use kernel::{Acted, Actions, Asked, Cause, Host, Opened, WeakHost, reasons};
use operations::Access;
use protocol::{Capability, FileState, Refusal, RefusalCode, Right, Value};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

/// На что меняют открытый проект.
pub enum Next {
    File(Box<ProjectFile>),
    New(Box<Project>),
}

/// Меняет открытый проект на другой.
pub trait ReplacesProject: Send + Sync {
    /// `unsaved` — что делать с тем, чего нет в файле. Сверять это надо в самый миг замены.
    fn replace(&self, next: Next, unsaved: Unsaved) -> Result<(), Refusal>;
}

/// Действия с файлом проекта: порт, которого ядро просит о них.
pub struct ProjectActions {
    /// Порт живёт внутри сессии, поэтому держать её сам не может.
    host: OnceLock<WeakHost>,
    home: ProjectHome,
    replaces: Arc<dyn ReplacesProject>,
}

impl ProjectActions {
    pub fn new(home: ProjectHome, replaces: Arc<dyn ReplacesProject>) -> Self {
        Self {
            host: OnceLock::new(),
            home,
            replaces,
        }
    }

    /// Сессия появляется позже своих портов.
    pub fn serve(&self, host: &Host) {
        // Второй сессии у порта не бывает.
        let _ = self.host.set(host.weak());
    }

    fn host(&self) -> Result<Host, Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))
    }

    fn save(&self, asked: &Asked) -> Result<Acted, Refusal> {
        let path = self.home.path().ok_or_else(not_named)?;
        self.write(&path, asked)
    }

    fn save_as(&self, asked: &Asked, input: &SaveAsInput) -> Result<Acted, Refusal> {
        let path = real(asked, &input.path)?;
        if !home::is_project_name(path) {
            return Err(not_here(reasons::FILE_WRONG_NAME).in_field("path"));
        }
        let is_own = self.home.is_at(path);
        if !is_own && input.if_exists == IfExists::Refuse && path.exists() {
            return Err(not_here(reasons::FILE_EXISTS).in_field("path"));
        }
        self.write(path, asked)
    }

    fn write(&self, path: &Path, asked: &Asked) -> Result<Acted, Refusal> {
        let host = self.host()?;
        let cause = Cause {
            client: Some(asked.client),
            operation: Some(asked.operation.clone()),
        };
        match write(&host, &self.home, path, cause) {
            // Какая версия легла в файл, скажет событие `saved`.
            Ok(()) => Ok(Acted::Done(Value::Null)),
            Err(NotWritten::Busy) => Err(busy()),
            Err(NotWritten::Replaced) => Err(not_here(reasons::PROJECT_REPLACED)),
            Err(NotWritten::File(error)) => {
                let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN);
                Err(refusal.with("why", why_not_written(&error)))
            }
            // Один счёт по просьбе не пишут.
            Err(NotWritten::Counter(_)) => Err(Refusal::new(RefusalCode::Failed)),
        }
    }

    fn open(&self, asked: &Asked, input: &OpenInput) -> Result<Acted, Refusal> {
        let path = real(asked, &input.path)?;
        self.check_unsaved(input.unsaved)?;
        let file = ProjectFile::read(path.to_owned()).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ);
            refusal.with("why", why_not_read(&error))
        })?;
        let next = Next::File(Box::new(file));
        self.replaces.replace(next, input.unsaved)?;
        Ok(Acted::Done(Value::Null))
    }

    fn start_new(&self, unsaved: Unsaved) -> Result<Acted, Refusal> {
        self.check_unsaved(unsaved)?;
        let next = Next::New(Box::new(Project::new(ProjectSettings::default())));
        self.replaces.replace(next, unsaved)?;
        Ok(Acted::Done(Value::Null))
    }

    /// Отказывает заранее, чтобы не читать файл зря. Последнее слово — у самой замены.
    fn check_unsaved(&self, unsaved: Unsaved) -> Result<(), Refusal> {
        let is_safe = has_nothing_to_lose(self.host()?.file_state());
        if is_safe || unsaved == Unsaved::Discard {
            return Ok(());
        }
        Err(not_here(reasons::PROJECT_UNSAVED).in_field("unsaved"))
    }
}

impl Actions for ProjectActions {
    fn list(&self) -> Vec<Capability> {
        described::all()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        match action {
            EXPORT => Err(no_engine()),
            SAVE if self.home.path().is_none() => Err(not_named()),
            SAVE | SAVE_AS if self.host()?.file_state() == FileState::Saving => Err(busy()),
            _ => Ok(()),
        }
    }

    fn access(&self, action: &str, input: &Value) -> Result<Vec<Access>, Refusal> {
        let file = |right, path| {
            vec![Access {
                right,
                path: Some(path),
            }]
        };
        Ok(match action {
            SAVE_AS => file(Right::WriteFiles, read::<SaveAsInput>(input)?.path),
            OPEN => file(Right::ReadFiles, read::<OpenInput>(input)?.path),
            _ => Vec::new(),
        })
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        match action {
            SAVE => self.save(asked),
            SAVE_AS => self.save_as(asked, &read(input)?),
            OPEN => self.open(asked, &read(input)?),
            NEW => self.start_new(read::<NewInput>(input)?.unsaved),
            EXPORT => Err(no_engine()),
            _ => Err(Refusal::new(RefusalCode::UnknownOperation).because(reasons::ACTION_UNKNOWN)),
        }
    }
}

/// Служба без окна: к проекту у неё ничего больше не привязано, и меняет его она сама.
pub struct ReplacesItself {
    host: OnceLock<WeakHost>,
    home: ProjectHome,
}

impl ReplacesItself {
    pub fn new(home: ProjectHome) -> Self {
        Self {
            host: OnceLock::new(),
            home,
        }
    }

    pub fn serve(&self, host: &Host) {
        // Второй сессии у службы не бывает.
        let _ = self.host.set(host.weak());
    }
}

impl ReplacesProject for ReplacesItself {
    fn replace(&self, next: Next, unsaved: Unsaved) -> Result<(), Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))?;
        let (opened, place) = match next {
            Next::File(file) => {
                let (opened, place) = file.split();
                (opened, Some(place))
            }
            Next::New(document) => (Opened::new(*document), None),
        };
        match unsaved {
            Unsaved::Refuse => host.open_over_saved(opened),
            Unsaved::Discard => host.open(opened),
        }?;
        self.home.settle(place);
        Ok(())
    }
}

/// Куда ведёт путь, который назвал клиент. Другого открывать нельзя: ссылку успели бы перевести.
fn real<'a>(asked: &'a Asked, sent: &str) -> Result<&'a Path, Refusal> {
    let real = asked.real(sent);
    real.map(kernel::RealPath::as_path)
        .ok_or_else(|| Refusal::new(RefusalCode::Forbidden).in_field("path"))
}

pub fn has_nothing_to_lose(file: FileState) -> bool {
    matches!(file, FileState::Saved | FileState::NeverSaved)
}

fn not_here(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

fn not_named() -> Refusal {
    not_here(reasons::PROJECT_NOT_NAMED)
}

fn busy() -> Refusal {
    Refusal::new(RefusalCode::Busy).because(reasons::FILE_BUSY)
}

fn no_engine() -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE)
}
