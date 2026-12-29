//! Чтение шаблона: распаковать картинки, подключить шрифты, прочитать монтаж.
use super::{ShelfPlaces, Template, TemplateProblem, store};
use crate::{
    font_shelf::FontShelf,
    model::project::{Project, TemplateMark},
    project_file::{LoadError, Renumbering, decode, decode_renumbered},
};
use lettering::Fonts;
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, BufReader, Read as _, Write},
    path::Path,
};
use template_file::{Folder, Limits, Manifest, ReadError, TemplateFile};

type Opened = TemplateFile<BufReader<File>>;

/// Читает шаблон.
pub(super) fn open(
    path: &Path,
    places: &ShelfPlaces,
    fonts: &Fonts,
) -> Result<Template, TemplateProblem> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut file = TemplateFile::open(BufReader::new(file), limits(places))?;
    let mark = mark_of(file.manifest()).ok_or_else(|| "it is damaged".to_owned())?;
    let bytes = file.project()?;
    let project = decode(&bytes).map_err(TemplateProblem::Montage)?;
    if project.parcel_subject().is_none() {
        return Err("there is no graphic in it".to_owned().into());
    }
    let mut files = HashMap::new();
    for attached in file.manifest().media.clone() {
        let place = store::keep(&places.files, attached.name(), |target| {
            file.unpack(Folder::Media, &attached, target)
        });
        files.insert(attached.name().to_owned(), place?);
    }
    let missing_fonts = connect_fonts(&mut file, places, fonts)?;
    let project = settle(project, &files)?;
    Ok(Template {
        mark,
        project,
        bytes,
        files,
        missing_fonts,
    })
}

pub(super) const fn limits(places: &ShelfPlaces) -> Limits {
    Limits {
        attachments: places.most_bytes,
    }
}

/// Переписывает присланный файл в `target`. Ошибка внутри — о самом файле, снаружи — о диске, на который пишут.
pub(super) fn copy(
    sent: &Path,
    places: &ShelfPlaces,
    target: &mut impl Write,
) -> io::Result<Result<(), TemplateProblem>> {
    let unread = |error: io::Error| TemplateProblem::File(error.to_string());
    let most = limits(places).whole_file();
    let too_large = || ReadError::TooLarge(places.most_bytes).into();
    let facts = match fs::metadata(sent) {
        Ok(facts) => facts,
        Err(error) => return Ok(Err(unread(error))),
    };
    // Канал или устройство читали бы без конца, а то и ждали бы вечно.
    if !facts.is_file() {
        return Ok(Err(ReadError::NotATemplate.into()));
    }
    if facts.len() > most {
        return Ok(Err(too_large()));
    }
    let mut source = match File::open(sent) {
        Ok(source) => source,
        Err(error) => return Ok(Err(unread(error))),
    };
    let mut piece = vec![0; 64 << 10];
    let mut size = 0;
    loop {
        let read = match source.read(&mut piece) {
            Ok(0) => return Ok(Ok(())),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Ok(Err(unread(error))),
        };
        size += read as u64;
        // Пока читают, файл может и вырасти.
        if size > most {
            return Ok(Err(too_large()));
        }
        target.write_all(&piece[..read])?;
    }
}

fn mark_of(manifest: &Manifest) -> Option<TemplateMark> {
    let number = |text: &str| u64::from_str_radix(text, 16).ok();
    Some(TemplateMark {
        key: number(&manifest.key)?,
        edition: number(&manifest.edition)?,
    })
}

/// Подключает приложенные шрифты, которых на компьютере нет, и называет те, взять которые негде.
fn connect_fonts(
    file: &mut Opened,
    places: &ShelfPlaces,
    fonts: &Fonts,
) -> Result<Vec<String>, ReadError> {
    let shelf = FontShelf::in_folder(places.fonts.clone());
    let mut missing = Vec::new();
    for font in file.manifest().fonts.clone() {
        if fonts.has_family(&font.family) {
            continue;
        }
        for attached in &font.files {
            let mut bytes = Vec::new();
            file.unpack(Folder::Fonts, attached, &mut bytes)?;
            let extension = attached.name().rsplit('.').next().unwrap_or("ttf");
            let name = format!("{}.{extension}", super::file_name(&font.family));
            match shelf.take(Path::new(&name), bytes, fonts) {
                Ok(added) => {
                    if let Some(error) = added.unsaved {
                        eprintln!("Шрифт шаблона {}: {error}", font.family);
                    }
                }
                Err(error) => eprintln!("Шрифт шаблона {}: {error:?}", font.family),
            }
        }
        if !fonts.has_family(&font.family) {
            missing.push(font.family);
        }
    }
    Ok(missing)
}

/// Файлы монтажа получают настоящие пути. Чужой путь в шаблоне означает, что его собирали не мы: открыть по
/// нему что-нибудь на этом компьютере нельзя.
fn settle(
    project: Project,
    files: &HashMap<String, std::path::PathBuf>,
) -> Result<Project, String> {
    let mut paths = project.media_sources().iter();
    if let Some(alien) = paths.find_map(|source| {
        let path = source.asset_path().unwrap_or_default();
        (!files.contains_key(path)).then(|| source.name().to_owned())
    }) {
        return Err(format!("“{alien}” is missing in it"));
    }
    Ok(at_home(project, files))
}

/// Монтаж шаблона с файлами, которые лежат уже здесь. За оригиналами с чужого компьютера следить нечего.
fn at_home(project: Project, files: &HashMap<String, std::path::PathBuf>) -> Project {
    let here = |name: &str| Some(files.get(name)?.to_string_lossy().into_owned());
    project.with_media_at(here).without_origins()
}

impl Template {
    /// Тот же монтаж под номерами, которые в проекте ещё свободны.
    pub(crate) fn renumbered(&self, numbers: Renumbering) -> Result<Project, LoadError> {
        let project = decode_renumbered(&self.bytes, numbers)?;
        Ok(at_home(project, &self.files))
    }
}
