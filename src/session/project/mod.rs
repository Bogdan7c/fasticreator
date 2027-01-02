//! Файл открытого проекта глазами чужой программы: сохранить, сохранить под другим именем, открыть, начать новый.
//!
//! Правила одни для окна и для службы без окна, и лежат они здесь. Пишет файл тот поток, который попросил: свёрнутое окно
//! записи не держит. Меняет открытый проект на другой тот, кто его показывает ([`ReplacesProject`]): у окна к проекту
//! привязано слишком многое, чтобы делать это без него.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `home` | Документ и место его файла меняются вместе |
//! | `beside` | Папка рядом с файлом: чья она и на что ссылается проект |
//! | `saving` | Одна начатая запись |
//! | `desk` | Стол, за которым дело с файлом ведут от просьбы до конца: человека о нужном спрашивает окно, а решают здесь |
//! | `desk::judge` | Что делать с работой, которой нет в файле: один ответ человеку и чужой программе |
//! | `aside` | Работа, которой не место в своём файле: куда её откладывают и что осталось от прошлых запусков |
//! | `proof` | Единственное место, где решают, что копия больше не нужна |
//! | `tidying` | Уборка лишних копий и файлов, из которых проект ушёл: только по доказательству и не в потоке окна |
//! | `checking` | «Сохранено» значит «на диске сейчас лежит наша работа»: в файл смотрят, прежде чем сказать, что терять нечего |
//! | `silent` | Запись, которой диск не отвечает: как от неё отступаются |
//! | `scribe` | Поток, который пишет по просьбе и по сроку: у окна и у службы один и тот же |
//! | `names` | Как называется файл проекта, куда ведёт его имя и что с ним разрешили сделать |
//! | `copies` | Копия работы, которой нет места в своём файле: как её кладут и узнают |
//! | `places` | Куда кладут копии и как их находит следующий запуск |
//! | `voices` | Записи голоса: когда следующему запуску предлагать их уже незачем |
//! | `in_time` | Дело с диском, которого ждут не дольше срока |
//! | `queue` | По одному файлу работают по очереди, и опоздавший снимок не ложится поверх нового |
//! | `errands` | Просьбы чужих программ, которые исполняет окно |
//! | `described` | Имена, входы и права действий |
mod aside;
mod beside;
mod changing;
mod checking;
mod copies;
mod described;
mod desk;
mod errands;
mod file;
mod home;
mod in_time;
mod in_turn;
mod lineage;
mod names;
mod places;
mod proof;
mod queue;
mod saving;
mod scribe;
mod silent;
#[cfg(test)]
pub mod slow_file;
#[cfg(test)]
mod tests;
mod tidying;
#[cfg(test)]
pub mod trial;
mod voices;

pub use aside::{Leaving, Left, NotSafe, PutAside};
pub use beside::Beside;
pub use checking::StillThere;
pub use copies::{BesideItsFile, KeptCopy, NotKept, Work};
pub use desk::{
    Choice, FileChoice, Opening, PendingIntent, Person, ProjectDesk, Replacement, SaveEvent,
    Unsaved, UnsavedChoice, Urgency, coming,
};
pub use errands::{Asker, Errand, Errands, Finding, Reply, Wish};
pub use file::ProjectFile;
pub use home::{Look, Next, NotBegun, ProjectHome, Reached};
pub use in_time::{LOOKS_EVERY, in_time, within};
pub use in_turn::{NextSave, Where};
pub use names::{ChosenFile, Destination, Spot, Wanted};
#[cfg(test)]
pub use places::Step;
pub use places::{
    Doubt, LeftCopy, LeftOver, Lifetime, Lost, Offered, PLACE_ANSWERS_WITHIN, SafePlaces, Search,
};
pub use saving::{NotWritten, Saving, StoreError, write};
pub use scribe::{Ended, NotNext, Scribe, SilentDisk, ThenWhat, Told};
pub use voices::is_in_project_file;

use crate::project_file::{FilePrint, FileTrouble, WriteError};
use described::{
    IfExists, NEW, NewInput, OPEN, OpenInput, SAVE, SAVE_AS, SaveAsInput, Source, read,
    why_not_written,
};
use document::disk;
use kernel::{Acted, Actions, Asked, Cause, Host, WeakHost, reasons};
use operations::Access;
use protocol::{Capability, FileState, Refusal, RefusalCode, Right, Value};
use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

/// Меняет открытый проект на другой.
pub trait ReplacesProject: Send + Sync {
    /// `leaving` — с каким проектом и с какой его работой согласились расстаться и где она отложена, если отложена. Сверяют это в самый миг
    /// замены.
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal>;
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
            IfExists::Refuse if !self.home.is_at(path) && disk::exists(path).unwrap_or(false) => {
                return Err(exists());
            }
            IfExists::Refuse => Destination::free(path),
            // Согласие — на то, что лежит там в миг просьбы.
            IfExists::Replace => match FilePrint::on_disk(path) {
                Ok(Some(seen)) => Destination::replacing(path, seen),
                Ok(None) => Destination::free(path),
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

    fn write(&self, to: Destination, asked: &Asked) -> Result<Acted, Refusal> {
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
            Err(NotWritten::Replaced) => Err(project_replaced()),
            Err(NotWritten::NotOurs(trouble)) => Err(not_ours(trouble)),
            Err(NotWritten::File(WriteError::PlaceTaken { .. })) => {
                Err(not_here(reasons::FILE_EXISTS))
            }
            Err(NotWritten::File(error)) => Err(not_written(&error)),
            // Один счёт по просьбе не пишут.
            Err(NotWritten::Counter(_)) => Err(Refusal::new(RefusalCode::Failed)),
            Err(why @ NotWritten::Silent) => Err(because_not_written(why.to_string())),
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
            OPEN => {
                let input = read::<OpenInput>(input)?;
                let path = match input.source()? {
                    Source::File(path) => path.to_owned(),
                    Source::NewestCopy => self.newest_copy()?,
                };
                let mut needed = file(Right::ReadFiles, path);
                needed.extend(input.unsaved.needs());
                needed
            }
            NEW => read::<NewInput>(input)?
                .unsaved
                .needs()
                .into_iter()
                .collect(),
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
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let host = host.ok_or_else(|| Refusal::new(RefusalCode::Unavailable))?;
        self.home.replace(&host, next, leaving)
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
    because_not_written(why_not_written(error))
}

fn because_not_written(why: String) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::FILE_NOT_WRITTEN);
    refusal.with("why", why)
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

fn project_replaced() -> Refusal {
    Refusal::new(RefusalCode::Conflict).because(reasons::PROJECT_REPLACED)
}

fn not_named() -> Refusal {
    not_here(reasons::PROJECT_NOT_NAMED)
}

fn busy() -> Refusal {
    Refusal::new(RefusalCode::Busy).because(reasons::FILE_BUSY)
}
