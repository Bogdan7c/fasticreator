//! Проверка строки целиком: что из неё подставят, где нашлась её картинка и поместятся ли слова.
//!
//! О файлах на диске спрашивают вызывающего: окно отвечает по памяти службы, чтение программы смотрит само.
use super::{Field, FoundPicture, RowFill, Trouble, fill_row};
use crate::model::{
    ids::{ClipId, MediaId},
    knowledge::Knowledge,
    outside::OutsideValue,
    project::Project,
    table::Table,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Что известно о месте файла.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whereabouts {
    /// Ответа нет: на файл ещё не смотрели или смотреть не дали.
    Unknown,
    Nowhere,
    /// Настоящий путь: человек мог назвать файл через ссылку, а проект знает его под настоящим. Ссылку переведут — станет другим и он.
    At(PathBuf),
}

/// Проверка строк одной таблицы для одной графики.
pub struct RowCheck<'a> {
    pub document: &'a Project,
    pub knowledge: &'a Knowledge,
    pub table: &'a Table,
    pub clip: ClipId,
    pub fields: &'a [Field],
    /// Картинки, место которых назвали сами: что написано в ячейке и какой это файл.
    pub located: &'a BTreeMap<String, PathBuf>,
    pub look: &'a dyn Fn(&Path) -> Whereabouts,
}

impl RowCheck<'_> {
    /// Читает строку и добавляет к найденному слова, которые не помещаются.
    pub fn row(&self, row: usize) -> RowFill {
        let find = |cell: &str| self.find(cell);
        let mut fill = fill_row(self.fields, self.table, row, &find);
        let Some(copy) = self.document.clip(self.clip) else {
            return fill;
        };
        let field_of = |id| self.fields.iter().find(|field| field.knob.id == id);
        for (id, value) in &fill.values {
            let OutsideValue::Words(words) = value else {
                continue;
            };
            let percent = (self.document.squeeze_in(copy, *id, words) * 100.0).round() as u32;
            if let Some(field) = field_of(*id).filter(|_| percent < 100) {
                let knob = field.knob.name.clone();
                fill.troubles.push(Trouble::Shrinks { knob, percent });
            }
        }
        let beyond = self
            .document
            .words_beyond_frame(copy, &fill.values, self.knowledge);
        for field in beyond.into_iter().filter_map(field_of) {
            let knob = field.knob.name.clone();
            fill.troubles.push(Trouble::BeyondFrame { knob });
        }
        fill
    }

    /// Картинка ячейки: названный файл, потом папка самой таблицы, потом материал проекта с таким именем.
    fn find(&self, cell: &str) -> FoundPicture {
        if let Some(file) = self.located.get(cell) {
            return self.at(file);
        }
        let written = Path::new(cell);
        let file = self.table.file();
        let folder = file.and_then(|file| Path::new(&file.path).parent());
        let beside = folder.map(|folder| folder.join(written));
        let named = beside.or_else(|| written.is_absolute().then(|| written.to_owned()));
        let found = named.map_or(FoundPicture::Missing, |file| self.at(&file));
        if !matches!(found, FoundPicture::Missing | FoundPicture::Unseen) {
            return found;
        }
        // По имени: файл могли ввезти из другой папки.
        let name = written.file_name().unwrap_or(written.as_os_str());
        let mut sources = self.document.media_sources().iter();
        let named = sources.find(|source| {
            let path = source.asset_path().map(Path::new);
            path.and_then(Path::file_name) == Some(name) || source.name() == cell
        });
        named.map_or(found, |source| FoundPicture::InLibrary(source.id()))
    }

    /// Этот самый файл.
    fn at(&self, file: &Path) -> FoundPicture {
        if let Some(media) = media_at(self.document, file) {
            return FoundPicture::InLibrary(media);
        }
        match (self.look)(file) {
            // В проекте файл лежит под настоящим путём, а строка могла назвать его через ссылку.
            Whereabouts::At(real) => match media_at(self.document, &real) {
                Some(media) => FoundPicture::InLibrary(media),
                None => FoundPicture::OnDisk(file.to_owned()),
            },
            Whereabouts::Nowhere => FoundPicture::Missing,
            Whereabouts::Unknown => FoundPicture::Unseen,
        }
    }
}

/// Материал проекта, который лежит в этом файле.
pub fn media_at(document: &Project, file: &Path) -> Option<MediaId> {
    let mut sources = document.media_sources().iter();
    let known = sources.find(|source| source.asset_path().map(Path::new) == Some(file));
    known.map(|source| source.id())
}
