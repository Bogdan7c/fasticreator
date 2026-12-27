//! Проверка и чтение пакета без исходной сессии. Содержимому не верят: длины ограничены, имена плоские, а
//! суммы сверяются до разбора.
use super::{
    Limit, PieceKind,
    limits::limits,
    manifest::{Fact, Hidden, MANIFEST, Manifest, Missing, PACKAGE_FORMAT, PackedFile, SEAL, Seal},
};
use crate::{
    block::checksum,
    entry::Period,
    forms::named_kinds,
    journal::{self, FileCheck},
    storage::{Storage, Storages, is_flat},
    story::Story,
    trigger::Fired,
};
use flate2::Crc;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    io::{self, Read},
    num::NonZeroUsize,
    path::Path,
};

/// Опись больше этого не бывает; предел защищает память от чужого файла.
const MOST_MANIFEST: u64 = 64 << 20;

#[derive(Debug)]
pub enum OpenError {
    /// Печати или описи нет: это не пакет или его не дописали.
    NotAPackage,
    /// Опись не сходится с печатью или не разбирается.
    ManifestIsDamaged,
    /// Пакет сделан более новой программой.
    TooNew {
        format: u32,
    },
    Storage(io::Error),
}

impl fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAPackage => formatter.write_str("это не пакет инцидента или он не дописан"),
            Self::ManifestIsDamaged => formatter.write_str("опись пакета испорчена"),
            Self::TooNew { format } => {
                write!(
                    formatter,
                    "пакет формата {format}, а программа знает до {PACKAGE_FORMAT}"
                )
            }
            Self::Storage(error) => write!(formatter, "пакет не читается: {error}"),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(error) => Some(error),
            Self::NotAPackage | Self::ManifestIsDamaged | Self::TooNew { .. } => None,
        }
    }
}

impl From<io::Error> for OpenError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::NotFound {
            Self::NotAPackage
        } else {
            Self::Storage(error)
        }
    }
}

named_kinds! {
    /// Что не так с файлом пакета.
    pub enum Problem {
        Absent = "absent",
        /// Длина не та, что в описи.
        WrongLength = "wrong_length",
        /// Содержимое не сходится с суммой.
        Damaged = "damaged",
        /// Имя выводит из папки пакета: такой файл не читают.
        BadName = "bad_name",
        Unreadable = "unreadable",
        /// В описи его нет: положили позже или не этой программой.
        Unlisted = "unlisted",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PackedFileCheck {
    pub name: String,
    pub kind: Option<PieceKind>,
    pub problem: Problem,
}

/// Итог проверки.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PackageCheck {
    /// Файлы, с которыми что-то не так. Пусто — пакет цел.
    pub damaged: Vec<PackedFileCheck>,
    /// Журнал внутри пакета. `None` — его нет или он не читается.
    pub journal: Option<FileCheck>,
    /// Что было, но отдавать не стали.
    pub hidden: Vec<Hidden>,
    /// Чего не было и почему.
    pub missing: Vec<Missing>,
    /// Каких выводов по этому пакету сделать нельзя.
    pub limits: Vec<Limit>,
}

impl PackageCheck {
    /// Дошло ли всё, что в пакет положили.
    pub fn is_whole(&self) -> bool {
        self.damaged.is_empty() && self.journal.as_ref().is_none_or(FileCheck::is_whole)
    }
}

pub struct Package {
    storage: Box<dyn Storage>,
    manifest: Manifest,
}

impl Package {
    pub fn open(storages: &dyn Storages, path: &Path) -> Result<Self, OpenError> {
        let mut storage = storages.folder(path)?;
        let seal: Seal = parsed(&read_whole(&mut *storage, SEAL, MOST_MANIFEST)?)?;
        let manifest = read_whole(&mut *storage, MANIFEST, MOST_MANIFEST)?;
        let is_sealed = manifest.len() as u64 == seal.manifest_bytes
            && checksum(&manifest) == seal.manifest_crc32;
        if !is_sealed {
            return Err(OpenError::ManifestIsDamaged);
        }
        // Версия узнаётся раньше остального: у новой описи поля могут быть другими.
        let Version { format } = parsed(&manifest)?;
        if format > PACKAGE_FORMAT {
            return Err(OpenError::TooNew { format });
        }
        Ok(Self {
            manifest: parsed(&manifest)?,
            storage,
        })
    }

    pub fn files(&self) -> &[PackedFile] {
        &self.manifest.files
    }

    pub fn facts(&self) -> &[Fact] {
        &self.manifest.facts
    }

    pub fn fired(&self) -> &[Fired] {
        &self.manifest.incident.fired
    }

    pub fn period(&self) -> Option<Period> {
        self.manifest.incident.period
    }

    pub fn started_unix_milliseconds(&self) -> Option<i64> {
        self.manifest.incident.started_unix_ms
    }

    pub fn created_unix_milliseconds(&self) -> i64 {
        self.manifest.created_unix_ms
    }

    /// Сверяет каждый файл с описью и говорит, чего не хватает и какие выводы из-за этого невозможны.
    pub fn check(&mut self) -> io::Result<PackageCheck> {
        let mut damaged = Vec::new();
        let mut present: BTreeSet<PieceKind> =
            self.manifest.facts.iter().map(|fact| fact.kind).collect();
        let lengths: BTreeMap<String, u64> = self
            .storage
            .files()?
            .into_iter()
            .map(|file| (file.name, file.bytes))
            .collect();
        for file in &self.manifest.files {
            match problem(&mut *self.storage, file, &lengths) {
                None => {
                    present.insert(file.kind);
                }
                Some(problem) => damaged.push(PackedFileCheck {
                    name: file.name.clone(),
                    kind: Some(file.kind),
                    problem,
                }),
            }
        }
        let is_listed = |name: &str| {
            let mut files = self.manifest.files.iter();
            name == SEAL || name == MANIFEST || files.any(|file| file.name == name)
        };
        let unlisted = lengths.keys().filter(|name| !is_listed(name));
        damaged.extend(unlisted.map(|name| PackedFileCheck {
            name: name.clone(),
            kind: None,
            problem: Problem::Unlisted,
        }));
        // Испорченный журнал всё равно читают: целые блоки в нём остались, а потери он назовёт сам.
        let read = self.story(NonZeroUsize::MAX).ok().flatten();
        let story = read.as_ref().map(|(story, _)| story);
        let limits = limits(&present, story);
        Ok(PackageCheck {
            damaged,
            limits,
            hidden: self.manifest.hidden.clone(),
            missing: self.manifest.missing.clone(),
            journal: read.map(|(_, check)| check),
        })
    }

    /// Записи пакета, не больше `most` последних. `None` — журнал в пакет не положили.
    pub fn story(&mut self, most: NonZeroUsize) -> io::Result<Option<(Story, FileCheck)>> {
        let mut files = self.manifest.files.iter();
        let Some(file) = files.find(|file| file.kind == PieceKind::Records) else {
            return Ok(None);
        };
        let bytes = read_whole(&mut *self.storage, &file.name, file.bytes)?;
        let mut story = Story::default();
        let read = journal::read_file(&bytes, &file.name, Period::ALWAYS, &mut story);
        Ok(Some((story.finish(Period::ALWAYS, most.get()), read.check)))
    }

    /// Содержимое файла. Испорченное не отдаётся.
    pub fn read(&mut self, name: &str) -> io::Result<Vec<u8>> {
        let mut files = self.manifest.files.iter();
        let not_found = || io::Error::new(io::ErrorKind::NotFound, "в описи такого файла нет");
        let file = files.find(|file| file.name == name).ok_or_else(not_found)?;
        let bytes = read_whole(&mut *self.storage, &file.name, file.bytes)?;
        if bytes.len() as u64 != file.bytes || checksum(&bytes) != file.crc32 {
            let damaged = "файл пакета не сходится с описью";
            return Err(io::Error::new(io::ErrorKind::InvalidData, damaged));
        }
        Ok(bytes)
    }
}

#[derive(serde::Deserialize)]
struct Version {
    format: u32,
}

fn parsed<Content: DeserializeOwned>(json: &[u8]) -> Result<Content, OpenError> {
    serde_json::from_slice(json).map_err(|_| OpenError::ManifestIsDamaged)
}

/// Читает не больше `most` байт: на сколько вырос файл сверх этого, видно и так.
fn read_whole(storage: &mut dyn Storage, name: &str, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    storage
        .open(name)?
        .take(most.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn problem(
    storage: &mut dyn Storage,
    file: &PackedFile,
    lengths: &BTreeMap<String, u64>,
) -> Option<Problem> {
    if !is_flat(&file.name) {
        return Some(Problem::BadName);
    }
    let length = match lengths.get(&file.name) {
        None => return Some(Problem::Absent),
        Some(length) => *length,
    };
    if length != file.bytes {
        return Some(Problem::WrongLength);
    }
    match checksum_of(storage, &file.name) {
        Err(_) => Some(Problem::Unreadable),
        Ok(sum) if sum != file.crc32 => Some(Problem::Damaged),
        Ok(_) => None,
    }
}

/// Сумма по частям: кусок пакета бывает больше свободной памяти.
fn checksum_of(storage: &mut dyn Storage, name: &str) -> io::Result<u32> {
    let mut content = storage.open(name)?;
    let mut sum = Crc::new();
    let mut portion = vec![0; 64 << 10];
    loop {
        match content.read(&mut portion) {
            Ok(0) => return Ok(sum.sum()),
            Ok(read) => sum.update(&portion[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}
