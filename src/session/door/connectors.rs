//! Коннекторы, которые завёл владелец: кто они, что им можно и отпечаток секрета. Файл `connectors.json` рядом с настройками,
//! открытый только владельцу. Самого секрета в нём нет.
//!
//! Не прочиталось — не разрешено: испорченный файл не пускает никого, и поверх него не пишут, пока владелец не разберётся.
use super::{private_file, profiles::Profile};
use channel::{Origin, Pass, SecretPrint};
use protocol::{ConnectorId, Grant, Secret};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    path::{Path, PathBuf},
};

pub(super) const FILE_NAME: &str = "connectors.json";
/// Версия файла: чужую не читают наугад.
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub id: ConnectorId,
    /// Как его зовёт владелец.
    pub name: String,
    pub profile: Profile,
    /// Отключённого не пускают, но права и секрет его целы.
    pub is_on: bool,
    /// Права, в порядке, в котором их сверяет ядро.
    pub grants: Vec<Grant>,
    /// Адреса страниц, которым можно стучаться от его имени.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<String>,
    /// Когда он подключался в последний раз: секунды от начала 1970 года.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    secret_sha256: Print,
}

/// Отпечаток секрета, как он записан в файле. В `Debug` его не видно: тот попадает и в журнал, и в чужие отчёты.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct Print(String);

impl Print {
    fn of(secret: &Secret) -> Self {
        Self(SecretPrint::of(secret).to_string())
    }
}

impl fmt::Debug for Print {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Print(hidden)")
    }
}

impl Connector {
    /// `None` — пускать нельзя: выключен или отпечаток испорчен.
    pub(super) fn pass(&self) -> Option<Pass> {
        let secret = SecretPrint::read(&self.secret_sha256.0).ok()?;
        let pages = self.pages.iter();
        self.is_on.then(|| Pass {
            connector: self.id.clone(),
            secret,
            pages: pages.filter_map(|page| Origin::new(page).ok()).collect(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    connectors: Vec<Connector>,
}

/// Почему со списком не вышло.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectorsError {
    /// Файл есть, но прочитать его нельзя. Поверх него не пишут.
    #[error("{} cannot be read: {why}", path.display())]
    Unreadable { path: PathBuf, why: String },
    #[error("{} cannot be written: {why}", path.display())]
    NotWritten { path: PathBuf, why: String },
    #[error("there is no such connector")]
    NotFound,
    #[error("a connector needs a name")]
    NoName,
    #[error("“{0}” is not an address of a page, like https://example.com or http://localhost:5173")]
    NotAPage(String),
    #[error("the system gave no random numbers for a secret")]
    NoRandomness,
}

/// Список вместе со своим файлом.
#[derive(Default)]
pub(super) struct Connectors {
    list: Vec<Connector>,
    /// `None` — хранить негде: список живёт до закрытия программы.
    path: Option<PathBuf>,
    problem: Option<ConnectorsError>,
    /// Что лежало в файле в последний раз.
    in_file: Option<InFile>,
}

/// Содержимое файла или почему его не взять. `Ok(None)` — файла нет.
type InFile = Result<Option<Vec<u8>>, String>;

impl Connectors {
    pub fn load(folder: Option<&Path>) -> Self {
        let mut connectors = Self {
            path: folder.map(|folder| folder.join(FILE_NAME)),
            ..Self::default()
        };
        connectors.refresh();
        connectors
    }

    /// Перечитывает файл, если его поменяли без нас. Отвечает, поменялось ли что-нибудь.
    pub fn refresh(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let in_file = private_file::read(path).map_err(|error| error.to_string());
        if self.in_file.as_ref() == Some(&in_file) {
            return false;
        }
        let list = match &in_file {
            Ok(Some(bytes)) => read_list(bytes),
            Ok(None) => Ok(Vec::new()),
            Err(why) => Err(why.clone()),
        };
        (self.list, self.problem) = match list {
            Ok(list) => (list, None),
            Err(why) => {
                let path = path.clone();
                (Vec::new(), Some(ConnectorsError::Unreadable { path, why }))
            }
        };
        self.in_file = Some(in_file);
        true
    }

    pub fn list(&self) -> &[Connector] {
        &self.list
    }

    pub fn problem(&self) -> Option<&ConnectorsError> {
        self.problem.as_ref()
    }

    /// Меняет список и записывает его. Не записалось — всё остаётся как было: права, которых нет в файле, после перезапуска
    /// исчезли бы. От чтения до записи список занят: правка, сделанная тем временем другой программой, иначе пропала бы.
    fn change<T>(
        &mut self,
        how: impl FnOnce(&mut Vec<Connector>) -> Result<T, ConnectorsError>,
    ) -> Result<T, ConnectorsError> {
        let turn = self.path.as_deref().map(private_file::Turn::wait);
        let _turn = turn.transpose().map_err(|error| self.not_written(&error))?;
        self.refresh();
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let mut list = self.list.clone();
        let done = how(&mut list)?;
        self.write(&list)?;
        self.list = list;
        Ok(done)
    }

    fn write(&mut self, list: &[Connector]) -> Result<(), ConnectorsError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let file = File {
            version: VERSION,
            connectors: list.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|error| error.to_string());
        let written = bytes.and_then(|bytes| {
            let written = private_file::replace(path, &bytes);
            written.map(|()| bytes).map_err(|error| error.to_string())
        });
        let bytes = written.map_err(|why| self.not_written(&why))?;
        self.in_file = Some(Ok(Some(bytes)));
        Ok(())
    }

    fn not_written(&self, why: &impl ToString) -> ConnectorsError {
        ConnectorsError::NotWritten {
            path: self.path.clone().unwrap_or_default(),
            why: why.to_string(),
        }
    }

    /// Заводит коннектор и отдаёт его секрет: больше его никто не покажет.
    pub fn add(
        &mut self,
        name: &str,
        profile: Profile,
        grants: Vec<Grant>,
    ) -> Result<(ConnectorId, Secret), ConnectorsError> {
        let name = plain_name(name)?;
        let secret = new_secret()?;
        let id = new_id(&name)?;
        let connector = Connector {
            id: id.clone(),
            name,
            profile,
            is_on: true,
            grants,
            pages: Vec::new(),
            last_seen: None,
            secret_sha256: Print::of(&secret),
        };
        self.change(|list| {
            list.push(connector);
            Ok(())
        })?;
        Ok((id, secret))
    }

    pub fn edit(
        &mut self,
        id: &ConnectorId,
        how: impl FnOnce(&mut Connector),
    ) -> Result<(), ConnectorsError> {
        self.change(|list| {
            let known = list.iter_mut().find(|one| one.id == *id);
            how(known.ok_or(ConnectorsError::NotFound)?);
            Ok(())
        })
    }

    pub fn rename(&mut self, id: &ConnectorId, name: &str) -> Result<(), ConnectorsError> {
        let name = plain_name(name)?;
        self.edit(id, |connector| connector.name = name)
    }

    /// Страницы записывают так, как их назовёт браузер.
    pub fn set_pages(&mut self, id: &ConnectorId, pages: &[String]) -> Result<(), ConnectorsError> {
        let pages = pages.iter().map(|page| {
            let origin = Origin::new(page.trim().trim_end_matches('/'));
            let origin = origin.map_err(|_| ConnectorsError::NotAPage(page.clone()))?;
            Ok(origin.to_string())
        });
        let pages = pages.collect::<Result<Vec<_>, _>>()?;
        self.edit(id, |connector| connector.pages = pages)
    }

    /// Прежний секрет с этого мига не годится.
    pub fn replace_secret(&mut self, id: &ConnectorId) -> Result<Secret, ConnectorsError> {
        let secret = new_secret()?;
        let print = Print::of(&secret);
        self.edit(id, |connector| connector.secret_sha256 = print)?;
        Ok(secret)
    }

    /// `seen` — когда коннектор подключался в последний раз, если подключался.
    pub fn remember_seen(
        &mut self,
        seen: impl Fn(&ConnectorId) -> Option<u64>,
    ) -> Result<(), ConnectorsError> {
        self.change(|list| {
            for connector in list {
                connector.last_seen = seen(&connector.id).or(connector.last_seen);
            }
            Ok(())
        })
    }

    pub fn remove(&mut self, id: &ConnectorId) -> Result<(), ConnectorsError> {
        self.change(|list| {
            let known = list.iter().position(|one| one.id == *id);
            list.remove(known.ok_or(ConnectorsError::NotFound)?);
            Ok(())
        })
    }
}

fn read_list(bytes: &[u8]) -> Result<Vec<Connector>, String> {
    let file: File = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    if file.version != VERSION {
        return Err(format!(
            "version {}, this program reads version {VERSION}",
            file.version
        ));
    }
    Ok(file.connectors)
}

/// Длиннее в списке не прочитать.
const LONGEST_NAME: usize = 60;

fn plain_name(name: &str) -> Result<String, ConnectorsError> {
    let name = name.trim();
    let shown = name.chars().filter(|sign| !sign.is_control());
    let name: String = shown.take(LONGEST_NAME).collect();
    (!name.is_empty())
        .then_some(name)
        .ok_or(ConnectorsError::NoName)
}

fn random<const COUNT: usize>() -> Result<String, ConnectorsError> {
    let mut bytes = [0; COUNT];
    getrandom::fill(&mut bytes).map_err(|_| ConnectorsError::NoRandomness)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Начало по имени помогает узнать свой секрет среди чужих, а случайные 256 бит — не подобрать.
fn new_secret() -> Result<Secret, ConnectorsError> {
    let text = format!("fcreator_{}", random::<32>()?);
    Secret::new(text).map_err(|_| ConnectorsError::NoRandomness)
}

/// Имя для программ: узнаваемое и неповторимое.
fn new_id(name: &str) -> Result<ConnectorId, ConnectorsError> {
    let mut words = String::new();
    for sign in name.chars().flat_map(char::to_lowercase) {
        if sign.is_ascii_alphanumeric() {
            words.push(sign);
        } else if !words.is_empty() && !words.ends_with('-') {
            words.push('-');
        }
    }
    let words = words.trim_matches('-');
    let start = if words.is_empty() { "client" } else { words };
    let id = format!("{start}-{}", random::<3>()?);
    ConnectorId::new(id).map_err(|_| ConnectorsError::NoName)
}
