//! Чтение шаблона: распаковать картинки, подключить шрифты, прочитать монтаж.
use super::{ShelfPlaces, Template, store};
use crate::{
    font_shelf::FontShelf,
    model::project::{Project, TemplateMark},
    project_file::{LoadError, Renumbering, decode, decode_renumbered},
    ui::notices,
};
use lettering::Fonts;
use std::{collections::HashMap, fs::File, io::BufReader, path::Path};
use template_file::{Folder, Limits, Manifest, ReadError, TemplateFile};

type Opened = TemplateFile<BufReader<File>>;

/// Читает шаблон. Отказ — слова для человека.
pub(super) fn open(path: &Path, places: &ShelfPlaces, fonts: &Fonts) -> Result<Template, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let limits = Limits {
        attachments: places.most_bytes,
    };
    let mut file = TemplateFile::open(BufReader::new(file), limits).map_err(words)?;
    let mark = mark_of(file.manifest()).ok_or("it is damaged")?;
    let bytes = file.project().map_err(words)?;
    let mut project = decode(&bytes).map_err(|error| notices::template_load_error(&error))?;
    if project.parcel_subject().is_none() {
        return Err("there is no graphic in it".to_owned());
    }
    let mut files = HashMap::new();
    for attached in file.manifest().media.clone() {
        let place = store::keep(&places.files, attached.name(), |target| {
            file.unpack(Folder::Media, &attached, target)
        });
        files.insert(attached.name().to_owned(), place.map_err(words)?);
    }
    let missing_fonts = connect_fonts(&mut file, places, fonts)?;
    settle(&mut project, &files)?;
    Ok(Template {
        mark,
        project,
        bytes,
        files,
        missing_fonts,
    })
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
) -> Result<Vec<String>, String> {
    let shelf = FontShelf::in_folder(places.fonts.clone());
    let mut missing = Vec::new();
    for font in file.manifest().fonts.clone() {
        if fonts.has_family(&font.family) {
            continue;
        }
        for attached in &font.files {
            let mut bytes = Vec::new();
            file.unpack(Folder::Fonts, attached, &mut bytes)
                .map_err(words)?;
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
    project: &mut Project,
    files: &HashMap<String, std::path::PathBuf>,
) -> Result<(), String> {
    let mut paths = project.media_sources().iter();
    if let Some(alien) = paths.find_map(|source| {
        let path = source.asset_path().unwrap_or_default();
        (!files.contains_key(path)).then(|| source.name().to_owned())
    }) {
        return Err(format!("“{alien}” is missing in it"));
    }
    project.relocate_media(|name| Some(files.get(name)?.to_string_lossy().into_owned()));
    // За файлами с чужого компьютера следить нечего.
    project.forget_origins();
    Ok(())
}

impl Template {
    /// Тот же монтаж под номерами, которые в проекте ещё свободны.
    pub(crate) fn renumbered(&self, numbers: Renumbering) -> Result<Project, LoadError> {
        let mut project = decode_renumbered(&self.bytes, numbers)?;
        project.relocate_media(|name| Some(self.files.get(name)?.to_string_lossy().into_owned()));
        project.forget_origins();
        Ok(project)
    }
}

fn words(error: ReadError) -> String {
    error.to_string()
}
