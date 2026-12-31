//! Файл открытого проекта глазами чужой программы: сохранить, сохранить под другим именем, открыть, начать новый.
//!
//! Правила одни для окна и для службы без окна, и лежат они здесь. Пишет файл тот поток, который попросил: свёрнутое окно
//! записи не держит. Меняет открытый проект на другой тот, кто его показывает ([`ReplacesProject`]): у окна к проекту
//! привязано слишком многое, чтобы делать это без него.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `home` | Документ и место его файла меняются вместе |
//! | `saving` | Одна начатая запись |
//! | `scribe` | Поток, который пишет по просьбе и по сроку: у окна и у службы один и тот же |
//! | `names` | Как называется файл проекта |
//! | `copies` | Копия работы, которой нет места в своём файле: как её узнают, переписывают и убирают |
//! | `places` | Куда кладут копии и как их находит следующий запуск |
//! | `in_time` | Дело с диском, которого ждут не дольше срока |
//! | `queue` | По одному файлу работают по очереди, и опоздавший снимок не ложится поверх нового |
//! | `errands` | Просьбы чужих программ, которые исполняет окно |
//! | `described` | Имена, входы и права действий |
mod copies;
mod described;
mod errands;
mod file;
mod home;
mod in_time;
mod names;
mod places;
mod queue;
mod saving;
mod scribe;
#[cfg(test)]
mod tests;

pub use copies::{KeptCopy, NotKept, Work};
pub use described::Unsaved;
pub use errands::{Asker, Errand, Errands, Wish};
pub use file::ProjectFile;
pub use home::{Destination, Look, Next, NotBegun, ProjectHome};
pub use in_time::{LOOKS_EVERY, in_time, within};
pub use names::ChosenFile;
pub use places::{Lifetime, Lost, PLACE_ANSWERS_WITHIN, SafePlaces};
pub use saving::{NotWritten, Saving, StoreError, write};
pub use scribe::{Ended, Scribe, Told};

use crate::{
    model::{project::Project, settings::ProjectSettings},
    project_file::{FilePrint, FileTrouble, WriteError},
};
use described::{
    IfExists, NEW, NewInput, OPEN, OpenInput, SAVE, SAVE_AS, SaveAsInput, read, why_not_read,
    why_not_written,
};
use kernel::{
    Acted, Actions, Asked, Cause, Host, Parting, ProjectTurn, WeakHost, WorkVersion, reasons,
};
use operations::Access;
use protocol::{Capability, FileState, Refusal, RefusalCode, Right, Value};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

/// Меняет открытый проект на другой.
pub trait ReplacesProject: Send + Sync {
    /// `parting` — с каким проектом и с какой его работой согласились расстаться. Сверяют это в самый миг замены.
    fn replace(&self, next: Next, parting: Parting) -> Result<(), Refusal>;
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
        self.write(Destination::OwnFile, asked)
    }

    fn save_as(&self, asked: &Asked, input: &SaveAsInput) -> Result<Acted, Refusal> {
        let path = real(asked, &input.path)?;
        if !names::is_project_name(path) {
            return Err(not_here(reasons::FILE_WRONG_NAME).in_field("path"));
        }
        let exists = || not_here(reasons::FILE_EXISTS).in_field("path");
        let to = match input.if_exists {
            // Последнее слово — в миг самой замены: файл мог появиться и после этого взгляда.
            IfExists::Refuse if !self.home.is_at(path) && path.exists() => return Err(exists()),
            IfExists::Refuse => Destination::FreeFile(path),
            // Согласие — на то, что лежит там в миг просьбы.
            IfExists::Replace => match FilePrint::on_disk(path) {
                Ok(Some(seen)) => Destination::Replacing { path, seen },
                Ok(None) => Destination::FreeFile(path),
                // Не прочесть — не сверить: такое не заменяют.
                Err(error) => {
                    let (path, kind) = (path.to_owned(), error.kind());
                    return Err(not_written(&WriteError::Write { path, kind }));
                }
            },
        };
        self.write(to, asked).map_err(|refusal| {
            let is_about_place = matches!(
                refusal.reason.as_deref(),
                Some(
                    reasons::FILE_EXISTS
                        | reasons::FILE_CHANGED_OUTSIDE
                        | reasons::FILE_OPEN_ELSEWHERE
                        | reasons::FILE_LOCK_UNREADABLE
                )
            );
            if is_about_place {
                refusal.in_field("path")
            } else {
                refusal
            }
        })
    }

    fn write(&self, to: Destination<'_>, asked: &Asked) -> Result<Acted, Refusal> {
        let host = self.host()?;
        let cause = Cause {
            client: Some(asked.client),
            operation: Some(asked.operation.clone()),
        };
        match write(&host, &self.home, to, asked.project, cause) {
            // Какая версия легла в файл, скажет событие `saved`, а под какой личностью проект открыт теперь — ответ.
            Ok(()) => {
                let saved = serde_json::to_value(host.saved_as(asked.project));
                let unknown = || Refusal::new(RefusalCode::OutcomeUnknown);
                saved.map(Acted::Done).map_err(|_| unknown())
            }
            Err(NotWritten::NoFile) => Err(not_named()),
            Err(NotWritten::Busy) => Err(busy()),
            Err(NotWritten::Replaced) => {
                Err(Refusal::new(RefusalCode::Conflict).because(reasons::PROJECT_REPLACED))
            }
            Err(NotWritten::NotOurs(trouble)) => Err(not_ours(trouble)),
            Err(NotWritten::File(WriteError::PlaceTaken { .. })) => {
                Err(not_here(reasons::FILE_EXISTS))
            }
            Err(NotWritten::File(error)) => Err(not_written(&error)),
            // Один счёт по просьбе не пишут.
            Err(NotWritten::Counter(_)) => Err(Refusal::new(RefusalCode::Failed)),
        }
    }

    fn open(&self, asked: &Asked, input: &OpenInput) -> Result<Acted, Refusal> {
        let path = real(asked, &input.path)?;
        self.check_unsaved(input.unsaved, input.work)?;
        let file = self.home.read(path.to_owned()).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_READ);
            refusal.with("why", why_not_read(&error))
        })?;
        let next = Next::File(Box::new(file));
        let parting = input.unsaved.parting(asked, input.work);
        self.replaces.replace(next, parting)?;
        self.opened_instead_of(asked.project)
    }

    fn start_new(&self, asked: &Asked, input: &NewInput) -> Result<Acted, Refusal> {
        self.check_unsaved(input.unsaved, input.work)?;
        let next = Next::New(Box::new(Project::new(ProjectSettings::default())));
        let parting = input.unsaved.parting(asked, input.work);
        self.replaces.replace(next, parting)?;
        self.opened_instead_of(asked.project)
    }

    /// Ответ о смене, которую просил клиент. Её номер берут не из «нынешнего события»: пока ответ составляют, человек мог
    /// открыть третий проект, и клиент принял бы его за свой. Замена удалась — значит, проект `former` сменила именно она.
    fn opened_instead_of(&self, former: ProjectTurn) -> Result<Acted, Refusal> {
        let opened = self.host()?.replaced_with(former);
        let output = opened.and_then(|opened| serde_json::to_value(opened).ok());
        let unknown = || Refusal::new(RefusalCode::OutcomeUnknown);
        output.map(Acted::Done).ok_or_else(unknown)
    }

    /// Отказывает заранее, чтобы не читать файл зря. Последнее слово — у самой замены.
    fn check_unsaved(&self, unsaved: Unsaved, seen: Option<WorkVersion>) -> Result<(), Refusal> {
        let host = self.host()?;
        let now = host.work_version();
        match host.file_state() {
            // Согласились потерять ровно то, что есть.
            _ if unsaved == Unsaved::Discard && seen == Some(now) => Ok(()),
            FileState::Saved | FileState::NeverSaved => Ok(()),
            // Мгновение, и терять будет нечего.
            FileState::Saving => Err(busy()),
            FileState::Unsaved | FileState::Failed => {
                let field = match unsaved {
                    Unsaved::Refuse => "unsaved",
                    Unsaved::Discard => "work",
                };
                let refusal = not_here(reasons::PROJECT_UNSAVED).in_field(field);
                Err(refusal.with("work", now.0))
            }
        }
    }
}

impl Unsaved {
    /// То же словами ядра. Согласие — на работу той версии, которую программа видела и назвала: о следующей правке она ещё не
    /// знает, сколько бы раз просьбу ни повторяли. Не назвала — терять не разрешено ничего.
    const fn parting(self, asked: &Asked, seen: Option<WorkVersion>) -> Parting {
        match (self, seen) {
            (Self::Discard, Some(seen)) => Parting::losing(asked.project, seen),
            (Self::Refuse, _) | (Self::Discard, None) => Parting::losing_nothing(asked.project),
        }
    }
}

impl Actions for ProjectActions {
    fn list(&self) -> Vec<Capability> {
        described::all()
    }

    fn ready(&self, action: &str) -> Result<(), Refusal> {
        match action {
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
            NEW => self.start_new(asked, &read(input)?),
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
    fn replace(&self, next: Next, parting: Parting) -> Result<(), Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))?;
        self.home.replace(&host, next, parting)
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

/// Беда с файлом именем из словаря причин.
const fn reason_of(trouble: FileTrouble) -> &'static str {
    match trouble {
        FileTrouble::ChangedOutside { .. } => reasons::FILE_CHANGED_OUTSIDE,
        FileTrouble::OpenElsewhere => reasons::FILE_OPEN_ELSEWHERE,
        FileTrouble::LockUnreadable => reasons::FILE_LOCK_UNREADABLE,
    }
}

fn not_written(error: &WriteError) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN);
    refusal.with("why", why_not_written(error))
}

fn not_ours(trouble: FileTrouble) -> Refusal {
    let code = match trouble {
        FileTrouble::ChangedOutside { .. } => RefusalCode::Conflict,
        // Не «занято»: тот, кто держит файл, может держать его весь день, и повторять просьбу незачем.
        FileTrouble::OpenElsewhere | FileTrouble::LockUnreadable => RefusalCode::NotAllowedHere,
    };
    Refusal::new(code).because(reason_of(trouble))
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
