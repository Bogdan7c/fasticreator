//! Запись пакета: рядом с целью, в новой папке со случайным именем, и одно переименование в конце. Отмена, предел или отказ диска
//! не оставляют на месте цели ничего. Убирая за собой, стирают поимённо только то, что записали сами: чужого, кто бы его сюда ни
//! положил, не трогают.
use super::{
    Draft, Evidence, Missing, WhyMissing,
    draft::{Content, Piece},
    manifest::{MANIFEST, Manifest, PACKAGE_FORMAT, PackedFile, SEAL, Seal},
};
use crate::storage::{Sink, Storage, Storages};
use flate2::Crc;
use std::{
    ffi::{OsStr, OsString},
    fmt::{self, Write as _},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// Просьба остановиться. Копии — одна и та же просьба.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Готовый пакет.
#[derive(Clone, Debug, PartialEq)]
pub struct Exported {
    pub path: PathBuf,
    pub bytes: u64,
    pub files: Vec<PackedFile>,
    /// Чего в нём нет, вместе с кусками, которые не удалось подготовить.
    pub missing: Vec<Missing>,
}

#[derive(Debug)]
pub enum ExportError {
    /// По этому пути уже что-то лежит.
    TargetIsTaken,
    /// У пути нет имени, под которым можно создать папку.
    NoName,
    Cancelled,
    /// Пакет больше предела. Начатое убрано.
    OverLimit {
        limit_bytes: u64,
    },
    Storage(io::Error),
    /// Пакет не записан, и начатое убрать не удалось: оно осталось здесь.
    LeftBehind {
        path: PathBuf,
        because: Box<ExportError>,
    },
}

impl fmt::Display for ExportError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TargetIsTaken => formatter.write_str("по этому пути уже что-то лежит"),
            Self::NoName => formatter.write_str("в пути нет имени пакета"),
            Self::Cancelled => formatter.write_str("запись пакета отменена"),
            Self::OverLimit { limit_bytes } => {
                write!(formatter, "пакет больше предела в {limit_bytes} байт")
            }
            Self::Storage(error) => write!(formatter, "пакет не записан: {error}"),
            Self::LeftBehind { path, because } => {
                write!(
                    formatter,
                    "{because}; начатое осталось в {}",
                    path.display()
                )
            }
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Storage(error) => Some(error),
            Self::LeftBehind { because, .. } => Some(because),
            Self::TargetIsTaken | Self::NoName | Self::Cancelled | Self::OverLimit { .. } => None,
        }
    }
}

impl From<io::Error> for ExportError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

impl Draft {
    /// Записывает выбранное в новую папку `target`. Единственное место, где пакет попадает на диск.
    pub fn export(
        &self,
        target: &Path,
        storages: &dyn Storages,
        cancel: &Cancel,
    ) -> Result<Exported, ExportError> {
        let name = target.file_name().ok_or(ExportError::NoName)?;
        if storages.is_taken(target)? {
            return Err(ExportError::TargetIsTaken);
        }
        if self.total().bytes > self.limit_bytes {
            return Err(ExportError::OverLimit {
                limit_bytes: self.limit_bytes,
            });
        }
        // Подложить что-нибудь под случайное имя заранее нельзя, а если оно всё же занято, папку заводить откажутся.
        let unfinished = target.with_file_name(unfinished_name(name)?);
        let mut parcel = Folder {
            storage: storages.create_folder(&unfinished)?,
            created: Vec::new(),
            limit_bytes: self.limit_bytes,
            written: 0,
            cancel,
        };
        let written = self.write_into(&mut parcel).and_then(|manifest| {
            // За время записи место могли занять: решает это само переименование.
            let published = storages.publish(&unfinished, target);
            published.map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => ExportError::TargetIsTaken,
                _ => error.into(),
            })?;
            Ok(manifest)
        });
        match written {
            Ok(manifest) => Ok(Exported {
                path: target.to_path_buf(),
                bytes: parcel.written,
                files: manifest.files,
                missing: manifest.missing,
            }),
            Err(error) => Err(match parcel.discard(storages, &unfinished) {
                Ok(()) => error,
                Err(_) => ExportError::LeftBehind {
                    path: unfinished,
                    because: Box::new(error),
                },
            }),
        }
    }

    fn write_into(&self, parcel: &mut Folder) -> Result<Manifest, ExportError> {
        let mut manifest = Manifest {
            format: PACKAGE_FORMAT,
            created_unix_ms: unix_milliseconds(SystemTime::now()),
            incident: self.incident.clone(),
            facts: Vec::new(),
            files: Vec::new(),
            hidden: self.hidden(),
            missing: self.missing().to_vec(),
        };
        for piece in self.pieces.iter().filter(|piece| piece.item.is_included) {
            if let Content::Facts(facts) = &piece.content {
                manifest.facts.extend(facts.iter().cloned());
                continue;
            }
            match parcel.put_piece(piece, &*self.evidence)? {
                Some(file) => manifest.files.push(file),
                None => manifest.missing.push(Missing {
                    kind: piece.item.kind,
                    why: WhyMissing::Failed,
                }),
            }
        }
        let bytes = serde_json::to_vec_pretty(&manifest).map_err(io::Error::from)?;
        let (manifest_bytes, manifest_crc32) = parcel.put(MANIFEST, &bytes)?;
        let seal = Seal {
            manifest_bytes,
            manifest_crc32,
        };
        // Печать последняя: пока её нет, пакет не считается законченным.
        parcel.put(SEAL, &serde_json::to_vec(&seal).map_err(io::Error::from)?)?;
        Ok(manifest)
    }
}

/// Папка, в которую пишется пакет. Завели её здесь же.
struct Folder<'a> {
    storage: Box<dyn Storage>,
    /// Файлы, которые записаны в неё нами.
    created: Vec<String>,
    limit_bytes: u64,
    written: u64,
    cancel: &'a Cancel,
}

impl Folder<'_> {
    /// Убирает начатое: свои файлы по списку, а потом папку, если в ней больше ничего нет.
    fn discard(&mut self, storages: &dyn Storages, path: &Path) -> io::Result<()> {
        for name in self.created.drain(..) {
            self.storage.remove(&name)?;
        }
        storages.remove_empty(path)
    }

    fn put(&mut self, name: &str, content: &[u8]) -> Result<(u64, u32), ExportError> {
        let mut outlet = self.outlet(name)?;
        let written = outlet.write_all(content);
        let finished = outlet.finish(written)?;
        self.written += finished.bytes;
        Ok((finished.bytes, finished.sum))
    }

    /// `None` — свидетельства не сумели подготовить кусок: пакет выйдет без него.
    fn put_piece(
        &mut self,
        piece: &Piece,
        evidence: &dyn Evidence,
    ) -> Result<Option<PackedFile>, ExportError> {
        let item = &piece.item;
        let name = format!("{:03}-{}.{}", item.id.0, item.kind.name(), piece.extension);
        let mut outlet = self.outlet(&name)?;
        let written = match &piece.content {
            Content::Ready(content) | Content::Captured(content, _) => outlet.write_all(content),
            Content::Asked(key) => evidence.write(key, &mut outlet, self.cancel),
            Content::Facts(_) => Ok(()),
        };
        let is_evidence_to_blame = written.is_err() && outlet.failure.is_none();
        if is_evidence_to_blame && !self.cancel.is_cancelled() {
            drop(outlet);
            self.storage.remove(&name)?;
            self.created.retain(|own| *own != name);
            return Ok(None);
        }
        let finished = outlet.finish(written)?;
        self.written += finished.bytes;
        Ok(Some(PackedFile {
            name,
            kind: item.kind,
            title: item.title.clone(),
            format: item.format.clone(),
            sensitivity: item.sensitivity.clone(),
            bytes: finished.bytes,
            crc32: finished.sum,
            capture: match &piece.content {
                Content::Captured(_, note) => Some((**note).clone()),
                _ => None,
            },
        }))
    }

    fn outlet(&mut self, name: &str) -> Result<Outlet, ExportError> {
        if self.cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        let sink = self.storage.create(name)?;
        self.created.push(name.to_owned());
        Ok(Outlet {
            sink,
            sum: Crc::new(),
            bytes: 0,
            room: self.limit_bytes.saturating_sub(self.written),
            limit_bytes: self.limit_bytes,
            cancel: self.cancel.clone(),
            failure: None,
        })
    }
}

/// Файл пакета: считает байты и сумму, держит предел и слышит отмену.
struct Outlet {
    sink: Box<dyn Sink>,
    sum: Crc,
    bytes: u64,
    room: u64,
    limit_bytes: u64,
    cancel: Cancel,
    /// Почему запись остановил сам пакет. Пусто при отказе — виноват тот, кто писал содержимое.
    failure: Option<ExportError>,
}

struct Finished {
    bytes: u64,
    sum: u32,
}

impl Outlet {
    fn stop(&mut self, failure: ExportError) -> io::Error {
        self.failure.get_or_insert(failure);
        io::Error::other("запись пакета остановлена")
    }

    fn finish(mut self, written: io::Result<()>) -> Result<Finished, ExportError> {
        let is_written = written.and_then(|()| self.flush());
        // Причина остановки важнее того, что о ней подумал пишущий, даже если он её проглотил.
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        if self.cancel.is_cancelled() {
            return Err(ExportError::Cancelled);
        }
        is_written?;
        self.sink.settle()?;
        Ok(Finished {
            bytes: self.bytes,
            sum: self.sum.sum(),
        })
    }
}

impl Write for Outlet {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(self.stop(ExportError::Cancelled));
        }
        if self.bytes + bytes.len() as u64 > self.room {
            let limit_bytes = self.limit_bytes;
            return Err(self.stop(ExportError::OverLimit { limit_bytes }));
        }
        match self.sink.write(bytes) {
            Ok(written) => {
                self.sum.update(&bytes[..written]);
                self.bytes += written as u64;
                Ok(written)
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => Err(error),
            Err(error) => Err(self.stop(error.into())),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let flushed = self.sink.flush();
        flushed.map_err(|error| self.stop(error.into()))
    }
}

/// Имя папки рядом с целью: переименование внутри одного носителя неделимо.
fn unfinished_name(target: &OsStr) -> io::Result<OsString> {
    let mut random = [0; 16];
    getrandom::fill(&mut random)?;
    let mut ending = String::from(".");
    for byte in random {
        // В строку пишется всегда.
        let _ = write!(ending, "{byte:02x}");
    }
    ending.push_str(".unfinished");
    let mut name = target.to_os_string();
    name.push(ending);
    Ok(name)
}

/// Часы до 1970 года дают ноль: настоящими такие не бывают.
pub(crate) fn unix_milliseconds(time: SystemTime) -> i64 {
    let passed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(passed.as_millis()).unwrap_or(i64::MAX)
}
