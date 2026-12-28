//! Каталог шрифтов: системные, встроенный и добавленные пользователем.
use crate::typeset::{TextBlock, Typeset};
use parley::{
    FontContext, FontStyle, LayoutContext,
    fontique::{Blob, Collection, CollectionOptions, FamilyId},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// Встроенный шрифт: есть всегда, поэтому новый титр одинаков на любом компьютере.
pub const DEFAULT_FAMILY: &str = "Inter Variable";

/// Файл встроенного шрифта: им же нарисован интерфейс.
pub const DEFAULT_FONT: &[u8] = include_bytes!("../fonts/InterVariable.ttf");

#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("this file is not a font")]
    NotAFont,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontOrigin {
    System,
    BuiltIn,
    /// Добавлен из файла.
    Imported,
}

/// Семейство шрифтов вместе с начертаниями.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFamily {
    pub name: String,
    pub origin: FontOrigin,
    /// Насыщенности по возрастанию; у переменного шрифта — обычный ряд от 100 до 900.
    pub weights: Vec<u16>,
    pub has_italic: bool,
}

struct State {
    fonts: FontContext,
    /// Рабочая память набора: переиспользуется между вызовами.
    scratch: LayoutContext<usize>,
    /// Откуда взялись несистемные семейства.
    added: HashMap<FamilyId, FontOrigin>,
    /// Готовый список семейств; пуст, пока его не спросили.
    listed: Option<Arc<[FontFamily]>>,
}

/// Имена семейств, которые лежат в файле шрифта. Каталога это не касается. Пусто — это не шрифт.
pub fn families_in(file: Vec<u8>) -> Vec<String> {
    let mut alone = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: false,
    });
    let found = alone.register_fonts(Blob::from(file), None).into_iter();
    let names = found.map(|(id, _)| alone.family_name(id).map(str::to_owned));
    names.collect::<Vec<_>>().into_iter().flatten().collect()
}

/// Больше файлов шрифтов не бывает: самые полные наборы иероглифов занимают около сотни мегабайт. Не настройка: предел бережёт память
/// программы от видео, которое назвали шрифтом.
const LARGEST_FILE: u64 = 256 << 20;

/// Читает файл шрифта. Огромный и то, что файлом не является, не читают вовсе.
pub fn read_font(file: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::ErrorKind;
    let facts = std::fs::metadata(file)?;
    // Канал или устройство читали бы без конца.
    if !facts.is_file() {
        return Err(ErrorKind::InvalidInput.into());
    }
    if facts.len() > LARGEST_FILE {
        return Err(ErrorKind::FileTooLarge.into());
    }
    std::fs::read(file)
}

/// Шрифты. Копия дешёвая, каталог один на всех; пользоваться можно из любого потока.
#[derive(Clone)]
pub struct Fonts {
    state: Arc<Mutex<State>>,
    generation: Arc<AtomicU64>,
}

/// Папка, откуда общий каталог берёт добавленные шрифты.
static IMPORTED_FOLDER: OnceLock<PathBuf> = OnceLock::new();

impl Fonts {
    /// Называет папку с добавленными шрифтами. Действует, только если общий каталог ещё не
    /// понадобился, поэтому вызывается в самом начале программы.
    pub fn take_imported_from(folder: PathBuf) {
        if IMPORTED_FOLDER.set(folder).is_err() {
            eprintln!("Папка со шрифтами уже выбрана.");
        }
    }

    /// Каталог, общий для всего процесса. Список системных шрифтов один, и рендер с окном
    /// обязаны видеть одинаковый набор: иначе курсор разойдётся с буквами.
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<Fonts> = OnceLock::new();
        SHARED.get_or_init(|| {
            let fonts = Self::new();
            if let Some(folder) = IMPORTED_FOLDER.get() {
                fonts.import_folder(folder);
            }
            fonts
        })
    }

    /// Отдельный каталог: системные шрифты и встроенный.
    pub fn new() -> Self {
        let mut state = State {
            fonts: FontContext::new(),
            scratch: LayoutContext::new(),
            added: HashMap::new(),
            listed: None,
        };
        state.register(DEFAULT_FONT.to_vec(), FontOrigin::BuiltIn);
        Self {
            state: Arc::new(Mutex::new(state)),
            generation: Arc::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Каталог остаётся целым, даже если набор текста в другом потоке упал.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Добавляет шрифт из содержимого файла и отдаёт имена его семейств.
    pub fn import(&self, file: Vec<u8>) -> Result<Vec<String>, FontError> {
        let names = self.lock().register(file, FontOrigin::Imported);
        if names.is_empty() {
            return Err(FontError::NotAFont);
        }
        self.generation.fetch_add(1, Ordering::Release);
        Ok(names)
    }

    /// Растёт с каждым добавленным шрифтом. Набранное раньше могло обойтись заменой, и его
    /// пора набрать заново.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Добавляет все шрифты папки. Испорченный файл не мешает остальным.
    fn import_folder(&self, folder: &Path) {
        let files = match std::fs::read_dir(folder) {
            Ok(files) => files,
            // Пока ничего не добавляли, папки нет.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => {
                eprintln!("Шрифты {}: {error}", folder.display());
                return;
            }
        };
        // Имя с точкой в начале — служебное: замок полки или черновик.
        let is_hidden = |file: &Path| {
            let name = file.file_name().unwrap_or_default();
            name.to_string_lossy().starts_with('.')
        };
        let files = files.filter_map(Result::ok).map(|file| file.path());
        for file in files.filter(|file| !is_hidden(file)) {
            let added = read_font(&file)
                .map_err(|error| error.to_string())
                .and_then(|bytes| self.import(bytes).map_err(|error| error.to_string()));
            if let Err(error) = added {
                eprintln!("Шрифт {}: {error}", file.display());
            }
        }
    }

    pub fn has_family(&self, name: &str) -> bool {
        self.lock().fonts.collection.family_id(name).is_some()
    }

    pub fn family(&self, name: &str) -> Option<FontFamily> {
        let mut state = self.lock();
        let id = state.fonts.collection.family_id(name)?;
        state.describe(id)
    }

    /// Содержимое файлов семейства. Файл, который не прочёлся, пропущен.
    pub(crate) fn bytes_of(&self, name: &str) -> Vec<Vec<u8>> {
        let mut state = self.lock();
        let State { fonts, .. } = &mut *state;
        let family = fonts.collection.family_by_name(name);
        let family = family
            .into_iter()
            .flat_map(|family| family.fonts().to_vec());
        let files = family.filter_map(|font| font.load(Some(&mut fonts.source_cache)));
        files.map(|blob| blob.as_ref().to_vec()).collect()
    }

    /// Все семейства по алфавиту.
    pub fn families(&self) -> Arc<[FontFamily]> {
        let mut state = self.lock();
        if let Some(listed) = &state.listed {
            return listed.clone();
        }
        let ids: Vec<FamilyId> = state.fonts.collection.family_ids().collect();
        let mut families: Vec<_> = ids
            .into_iter()
            .filter_map(|id| state.describe(id))
            // Имя с точкой в начале — служебный шрифт системы.
            .filter(|family| !family.name.starts_with('.'))
            .collect();
        families.sort_by_cached_key(|family| family.name.to_lowercase());
        let listed: Arc<[FontFamily]> = families.into();
        state.listed = Some(listed.clone());
        listed
    }

    /// Расставляет буквы.
    pub fn typeset(&self, block: &TextBlock) -> Typeset {
        let mut state = self.lock();
        let State { fonts, scratch, .. } = &mut *state;
        Typeset::new(fonts, scratch, block)
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    fn register(&mut self, file: Vec<u8>, origin: FontOrigin) -> Vec<String> {
        self.listed = None;
        let added = self.fonts.collection.register_fonts(Blob::from(file), None);
        let mut names = Vec::new();
        for (id, _) in added {
            self.added.insert(id, origin);
            names.extend(self.fonts.collection.family_name(id).map(str::to_owned));
        }
        names
    }

    fn describe(&mut self, id: FamilyId) -> Option<FontFamily> {
        let family = self.fonts.collection.family(id)?;
        let mut weights: Vec<u16> = Vec::new();
        for font in family.fonts() {
            let own = font.weight().value().round() as u16;
            let range = font
                .axes()
                .iter()
                .find(|axis| axis.tag.to_be_bytes() == *b"wght")
                .map(|axis| axis.min..=axis.max);
            match range {
                Some(range) => weights.extend(
                    (1..=9)
                        .map(|step| step * 100)
                        .filter(|weight| range.contains(&f32::from(*weight))),
                ),
                None => weights.push(own),
            }
        }
        weights.sort_unstable();
        weights.dedup();
        let has_italic = family.fonts().iter().any(|font| {
            font.style() != FontStyle::Normal || font.has_italic_axis() || font.has_slant_axis()
        });
        Some(FontFamily {
            name: family.name().to_owned(),
            origin: self.added.get(&id).copied().unwrap_or(FontOrigin::System),
            weights,
            has_italic,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_family_is_always_there_with_its_whole_range() {
        let family = Fonts::new().family(DEFAULT_FAMILY).expect("встроенный");
        assert_eq!(family.origin, FontOrigin::BuiltIn);
        assert_eq!(
            family.weights,
            (1..=9).map(|step| step * 100).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_file_that_is_not_a_font_is_refused_and_changes_nothing() {
        let fonts = Fonts::new();
        let before = fonts.families().len();
        assert!(fonts.import(b"plain text".to_vec()).is_err());
        assert_eq!(fonts.families().len(), before);
    }

    #[test]
    fn an_imported_family_is_found_by_name() {
        let fonts = Fonts::new();
        let file = include_bytes!("../../../src/theme/fonts/JetBrainsMono-Regular.ttf");
        let names = fonts.import(file.to_vec()).expect("шрифт");
        let family = fonts.family(&names[0]).expect("семейство на месте");
        assert_eq!(family.origin, FontOrigin::Imported);
        assert!(
            fonts.has_family(&names[0].to_uppercase()),
            "регистр не важен"
        );
        assert!(
            fonts
                .families()
                .iter()
                .any(|family| family.name == names[0])
        );
        assert_eq!(fonts.generation(), 1);
    }

    #[test]
    fn a_folder_gives_its_fonts_and_skips_broken_files() {
        let folder = std::env::temp_dir().join(format!("lettering-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("папка");
        let font = include_bytes!("../../../src/theme/fonts/JetBrainsMono-Regular.ttf");
        std::fs::write(folder.join("mono.ttf"), font).expect("запись");
        std::fs::write(folder.join("notes.txt"), b"plain text").expect("запись");
        let fonts = Fonts::new();
        fonts.import_folder(&folder);
        fonts.import_folder(&folder.join("нет такой"));
        std::fs::remove_dir_all(&folder).expect("своя папка удаляется");
        assert_eq!(fonts.generation(), 1);
    }
}
