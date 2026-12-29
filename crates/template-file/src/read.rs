//! Чтение шаблона, который мог прислать кто угодно.
use crate::{
    manifest::{AttachedFile, FORMAT, FORMER_FORMAT, Folder, Manifest, VERSION},
    print::Hashing,
    write::{MANIFEST, PROJECT},
};
use std::io::{self, Read, Seek, Write};
use zip::{ZipArchive, result::ZipError};

/// Опись — это список коротких имён.
const MOST_MANIFEST: u64 = 4 << 20;
/// Монтаж хранит числа и слова. Больше бывает только у подделки, которая распаковывается без конца.
const MOST_PROJECT: u64 = 256 << 20;

/// Сколько места готовы отдать приложениям.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub attachments: u64,
}

impl Limits {
    /// Больше этого годный файл не занимает, как бы плохо ни сжалось его содержимое: приложения, монтаж, опись и имена частей архива.
    pub const fn whole_file(self) -> u64 {
        // Имён в архиве столько же, сколько в описи, и каждое записано там дважды.
        self.attachments
            .saturating_add(MOST_PROJECT + 3 * MOST_MANIFEST)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("it is not a template")]
    NotATemplate,
    #[error("it was made by a newer version")]
    TooNew,
    #[error("“{0}” is missing in it")]
    Missing(String),
    #[error("a file in it is damaged")]
    Damaged,
    #[error("it takes more than {} MB", .0 >> 20)]
    TooLarge(u64),
    #[error(transparent)]
    Disk(#[from] io::Error),
}

impl From<ZipError> for ReadError {
    fn from(error: ZipError) -> Self {
        match error {
            ZipError::Io(error) => Self::Disk(error),
            _ => Self::Damaged,
        }
    }
}

/// Открытый файл шаблона.
pub struct TemplateFile<R> {
    archive: ZipArchive<R>,
    manifest: Manifest,
    /// Сколько ещё места можно занять приложениями.
    room: u64,
    limits: Limits,
}

impl<R: Read + Seek> TemplateFile<R> {
    pub fn open(source: R, limits: Limits) -> Result<Self, ReadError> {
        let mut archive = ZipArchive::new(source).map_err(|error| match error {
            ZipError::Io(error) if error.kind() != io::ErrorKind::UnexpectedEof => {
                ReadError::Disk(error)
            }
            _ => ReadError::NotATemplate,
        })?;
        let bytes = whole(&mut archive, MANIFEST, MOST_MANIFEST).map_err(|error| match error {
            ReadError::Missing(_) => ReadError::NotATemplate,
            error => error,
        })?;
        /// Шапка читается первой: остальное у новой версии может быть устроено иначе.
        #[derive(serde::Deserialize)]
        struct Header {
            format: String,
            version: u32,
        }
        let header: Header = serde_json::from_slice(&bytes).map_err(|_| ReadError::NotATemplate)?;
        if ![FORMAT, FORMER_FORMAT].contains(&header.format.as_str()) || header.version == 0 {
            return Err(ReadError::NotATemplate);
        }
        if header.version > VERSION {
            return Err(ReadError::TooNew);
        }
        Ok(Self {
            archive,
            manifest: serde_json::from_slice(&bytes).map_err(|_| ReadError::Damaged)?,
            room: limits.attachments,
            limits,
        })
    }

    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Монтаж как он записан.
    pub fn project(&mut self) -> Result<Vec<u8>, ReadError> {
        whole(&mut self.archive, PROJECT, MOST_PROJECT)
    }

    /// Пишет приложение в `target` и сверяет его с отпечатком. При отказе записанному верить нельзя.
    pub fn unpack(
        &mut self,
        folder: Folder,
        file: &AttachedFile,
        target: impl Write,
    ) -> Result<(), ReadError> {
        let place = file.place(folder);
        let entry = self.archive.by_name(&place);
        let entry = entry.map_err(|error| missing(error, &place))?;
        let mut target = Hashing::new(target);
        // Размер в архиве написан автором файла: верить можно только тому, что распаковалось.
        let taken = io::copy(&mut entry.take(self.room.saturating_add(1)), &mut target);
        let taken = taken.map_err(damaged)?;
        self.room = self
            .room
            .checked_sub(taken)
            .ok_or(ReadError::TooLarge(self.limits.attachments))?;
        if target.finish().to_string() != file.print() {
            return Err(ReadError::Damaged);
        }
        Ok(())
    }
}

fn whole<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    most: u64,
) -> Result<Vec<u8>, ReadError> {
    let entry = archive
        .by_name(name)
        .map_err(|error| missing(error, name))?;
    let mut bytes = Vec::new();
    let read = entry.take(most + 1).read_to_end(&mut bytes);
    if read.map_err(damaged)? as u64 > most {
        return Err(ReadError::TooLarge(most));
    }
    Ok(bytes)
}

fn missing(error: ZipError, name: &str) -> ReadError {
    match error {
        ZipError::FileNotFound => ReadError::Missing(name.to_owned()),
        error => error.into(),
    }
}

/// Испорченное сжатие и неверная контрольная сумма приходят как ошибки чтения.
fn damaged(error: io::Error) -> ReadError {
    match error.kind() {
        io::ErrorKind::InvalidData
        | io::ErrorKind::InvalidInput
        | io::ErrorKind::UnexpectedEof
        | io::ErrorKind::Other => ReadError::Damaged,
        _ => ReadError::Disk(error),
    }
}
