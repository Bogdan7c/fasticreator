//! Запись шаблона.
use crate::manifest::{AttachedFile, Folder, Manifest};
use std::io::{self, Read, Seek, Write};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

/// Что приложить: имя и откуда читать.
pub struct Attachment<'a> {
    pub folder: Folder,
    pub file: AttachedFile,
    pub content: Box<dyn Read + 'a>,
}

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error(transparent)]
    Archive(#[from] zip::result::ZipError),
    #[error(transparent)]
    Disk(#[from] io::Error),
    #[error(transparent)]
    Manifest(#[from] serde_json::Error),
}

pub(crate) const MANIFEST: &str = "template.json";
pub(crate) const PROJECT: &str = "project.json";

/// Пишет шаблон. Приложения читаются по одному: большой файл не занимает память целиком.
pub fn write<'a, W: Write + Seek>(
    target: W,
    manifest: &Manifest,
    project: &[u8],
    attachments: impl Iterator<Item = io::Result<Attachment<'a>>>,
) -> Result<W, WriteError> {
    let mut archive = ZipWriter::new(target);
    let packed = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // Картинки и видео уже сжаты, второй раз они не уменьшатся.
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    archive.start_file(MANIFEST, packed)?;
    archive.write_all(&serde_json::to_vec_pretty(manifest)?)?;
    archive.start_file(PROJECT, packed)?;
    archive.write_all(project)?;
    for attachment in attachments {
        let mut attachment = attachment?;
        let options = match attachment.folder {
            Folder::Media => stored,
            Folder::Fonts => packed,
        };
        archive.start_file(attachment.file.place(attachment.folder), options)?;
        io::copy(&mut attachment.content, &mut archive)?;
    }
    Ok(archive.finish()?)
}
