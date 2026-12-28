//! Запись шаблона: собрать картинки и шрифты, назвать издание, сложить всё в один файл.
use super::{
    ShelfPlaces,
    store::{self, Over},
};
use crate::{
    model::project::{Project, TemplateMark},
    project_file::{ProjectRecord, WriteError, encode},
};
use document::file_stamp::FileStamp;
use lettering::{FontLuggage, Fonts};
use std::{
    collections::HashMap,
    fs::File,
    io,
    path::{Path, PathBuf},
};
use template_file::{AttachedFile, AttachedFont, Attachment, Folder, Manifest, print_of};

/// Что и куда сохранить.
#[derive(Debug)]
pub(crate) struct TemplateDraft {
    /// Графика со всем, что ей нужно: см. [`Project::parcel_of`].
    pub(crate) parcel: Project,
    pub(crate) place: DraftPlace,
}

/// Куда лечь шаблону.
#[derive(Debug, Clone)]
pub(crate) enum DraftPlace {
    /// Свободное место для нового.
    New(PathBuf),
    /// Файл прежнего издания, каким его видели, и номер шаблона.
    NewEdition {
        path: PathBuf,
        seen: FileStamp,
        key: u64,
    },
}

/// Записанный шаблон.
#[derive(Debug)]
pub(super) struct Packed {
    pub(super) path: PathBuf,
    pub(super) mark: TemplateMark,
    /// Шрифты, которые приложить не вышло.
    pub(super) left_fonts: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum PackError {
    #[error("“{0}” is missing")]
    FileMissing(String),
    #[error("its files take {} MB, and the limit is {} MB", .size >> 20, .limit >> 20)]
    TooLarge { size: u64, limit: u64 },
    #[error("the graphic could not be written")]
    Project(WriteError),
    #[error(transparent)]
    Archive(#[from] template_file::WriteError),
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// Приложение, которое ещё предстоит записать.
struct Enclosure {
    folder: Folder,
    file: AttachedFile,
    from: From,
}

enum From {
    Disk(PathBuf),
    Memory(Vec<u8>),
}

impl Enclosure {
    fn open(&self) -> io::Result<Attachment<'_>> {
        Ok(Attachment {
            folder: self.folder,
            file: self.file.clone(),
            content: match &self.from {
                From::Disk(path) => Box::new(File::open(path)?),
                From::Memory(bytes) => Box::new(bytes.as_slice()),
            },
        })
    }
}

pub(super) fn pack(
    draft: TemplateDraft,
    places: &ShelfPlaces,
    fonts: &Fonts,
) -> Result<Packed, PackError> {
    let mut enclosures = Vec::new();
    let mut size = 0;
    let (parcel, media) = take_media(draft.parcel, &mut enclosures, &mut size, places.most_bytes)?;
    let (attached, left_fonts) = take_fonts(&parcel, fonts, &mut enclosures, &mut size)?;
    if size > places.most_bytes {
        let limit = places.most_bytes;
        return Err(PackError::TooLarge { size, limit });
    }
    let project = encode(ProjectRecord::excerpt(&parcel)).map_err(PackError::Project)?;
    // Имена картинок сделаны из их содержимого и записаны в монтаже: другая картинка — другое издание.
    let edition = print_of(project.as_slice())?.short();
    let (path, over, key) = match draft.place {
        DraftPlace::New(path) => (path, Over::Nothing, new_key(edition)?),
        DraftPlace::NewEdition { path, seen, key } => (path, Over::Same(seen), key),
    };
    let mark = TemplateMark { key, edition };
    let mut manifest = Manifest::new(format!("{key:016x}"), format!("{edition:016x}"));
    manifest.media = media;
    manifest.fonts = attached;
    store::put_whole(&path, over, |target| {
        let attachments = enclosures.iter().map(Enclosure::open);
        template_file::write(target, &manifest, &project, attachments).map(drop)
    })
    .map_err(PackError::Archive)?;
    Ok(Packed {
        path,
        mark,
        left_fonts,
    })
}

/// Номер нового шаблона: содержимое у двух шаблонов бывает одинаковым, а время нет.
fn new_key(edition: u64) -> io::Result<u64> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.unwrap_or_default().as_nanos();
    let salt = format!("{edition}-{now}-{}", std::process::id());
    Ok(print_of(salt.as_bytes())?.short())
}

/// Прикладывает файлы монтажа. Отдаёт монтаж, где вместо путей к ним стоят имена внутри шаблона.
fn take_media(
    parcel: Project,
    enclosures: &mut Vec<Enclosure>,
    size: &mut u64,
    limit: u64,
) -> Result<(Project, Vec<AttachedFile>), PackError> {
    let mut names: HashMap<String, AttachedFile> = HashMap::new();
    let mut listed: Vec<AttachedFile> = Vec::new();
    for source in parcel.media_sources() {
        let missing = || PackError::FileMissing(source.name().to_owned());
        let path = source.asset_path().ok_or_else(missing)?;
        if names.contains_key(path) {
            continue;
        }
        let place = Path::new(path);
        let content = File::open(place).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => missing(),
            _ => PackError::Disk(error),
        })?;
        *size += content.metadata()?.len();
        // Огромный файл незачем и читать.
        if *size > limit {
            return Err(PackError::TooLarge { size: *size, limit });
        }
        let extension = place.extension().and_then(|it| it.to_str());
        let file = AttachedFile::new(print_of(content)?, extension.unwrap_or_default());
        if !listed.contains(&file) {
            listed.push(file.clone());
            enclosures.push(Enclosure {
                folder: Folder::Media,
                file: file.clone(),
                from: From::Disk(place.to_owned()),
            });
        }
        names.insert(path.to_owned(), file);
    }
    let packed = parcel.with_media_at(|path| Some(names.get(path)?.name().to_owned()));
    Ok((packed, listed))
}

/// Прикладывает шрифты, которые это разрешают, и называет остальные.
fn take_fonts(
    parcel: &Project,
    fonts: &Fonts,
    enclosures: &mut Vec<Enclosure>,
    size: &mut u64,
) -> Result<(Vec<AttachedFont>, Vec<String>), PackError> {
    let mut attached = Vec::new();
    let mut left = Vec::new();
    for family in parcel.font_families() {
        let files = match fonts.luggage(&family) {
            FontLuggage::BuiltIn => continue,
            FontLuggage::Files(files) => files,
            FontLuggage::Forbidden | FontLuggage::Missing => {
                left.push(family.clone());
                Vec::new()
            }
        };
        let mut names = Vec::new();
        for font in files {
            *size += font.bytes.len() as u64;
            let file = AttachedFile::new(print_of(font.bytes.as_slice())?, font.extension);
            names.push(file.clone());
            enclosures.push(Enclosure {
                folder: Folder::Fonts,
                file,
                from: From::Memory(font.bytes),
            });
        }
        attached.push(AttachedFont {
            family,
            files: names,
        });
    }
    // Два семейства бывают в одном файле.
    let mut seen = std::collections::HashSet::new();
    enclosures.retain(|it| it.folder == Folder::Media || seen.insert(it.file.clone()));
    Ok((attached, left))
}
