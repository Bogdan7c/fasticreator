//! Выбор файла проекта: системный диалог и подставной выбор для тестов.
//!
//! Панели не открывают диалоги сами: путь выбирает приложение, а тесты подставляют
//! собственный выбор. Поэтому логика New/Open/Save As проверяется без окна выбора файла:
//! сам системный диалог headless-тестами не проверяется и помечен как ручная проверка.

// Импортируем путь файла проекта.
use super::table_desk;
use crate::{drawings, template_shelf};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use winit::window::Window;

// Импортируем константы файла проекта: имя файла по умолчанию и его расширение.
use crate::project_file::{DEFAULT_FILE_NAME, FILE_EXTENSION, FORMER_FILE_EXTENSIONS};

/// Выбор файла пользователем. `None` и пустой список — диалог закрыт без выбора.
pub trait FilePicker: Send + Sync {
    /// Ответа ждут от человека, поэтому диалог показывает отдельный поток.
    /// Подставной выбор в тестах отвечает сразу.
    fn waits_for_human(&self) -> bool {
        false
    }
    fn pick_project_to_open(&self) -> Option<PathBuf>;
    /// Куда записать проект. Предложенный путь может быть одним именем, без папки.
    fn pick_project_to_save(&self, suggested: &Path) -> Option<PathBuf>;
    /// Файлы материала. Список, потому что материал ввозят пачкой.
    fn pick_media_files(&self) -> Vec<PathBuf>;
    fn pick_lut_file(&self) -> Option<PathBuf>;
    fn pick_font_file(&self) -> Option<PathBuf>;
    /// Куда записать готовое видео. О замене файла спрашивает сам диалог.
    fn pick_video_to_save(&self, suggested: &Path) -> Option<PathBuf>;
    fn pick_subtitles_to_save(&self, suggested: &Path) -> Option<PathBuf>;
    /// Куда записать отчёт о происшествии: это папка, которой ещё нет. Подставному выбору он обычно не нужен.
    fn pick_report_to_save(&self, _: &Path) -> Option<PathBuf> {
        None
    }
    /// Рисунки SVG. Подставному выбору они обычно не нужны.
    fn pick_drawings(&self, _: DrawingChoice) -> Vec<PathBuf> {
        Vec::new()
    }
    /// Файл таблицы. Подставному выбору он обычно не нужен.
    fn pick_table_file(&self) -> Option<PathBuf> {
        None
    }
    /// Папка, внутрь которой что-то положат. Подставному выбору она обычно не нужна.
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
}

// Расширения материала, которые предлагает диалог импорта.
//
// Это подсказка для выбора файла, а не подтверждение кодека: вид и длительность называет
// разбор, поэтому список расширений ничего не решает и лежит рядом с диалогом.
const MEDIA_FILTER_NAME: &str = "Media files";
// Расширения, которые диалог показывает по умолчанию.
const MEDIA_EXTENSIONS: [&str; 20] = [
    "mp4", "mov", "mkv", "webm", "avi", "m4v", // видео
    "wav", "mp3", "m4a", "aac", "flac", "ogg", "opus", // звук
    "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", // картинки
];

/// Сколько рисунков выбирают.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawingChoice {
    One,
    Many,
}

/// Системный диалог рабочего стола: на Linux он работает через xdg-desktop-portal.
#[derive(Debug, Default, Clone)]
pub struct SystemFilePicker {
    /// Окно редактора: диалог остаётся поверх него и не теряется за другими окнами.
    owner: Option<Arc<Window>>,
}

impl SystemFilePicker {
    pub fn over(window: Arc<Window>) -> Self {
        Self {
            owner: Some(window),
        }
    }

    fn dialog(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.owner {
            Some(window) => dialog.set_parent(window.as_ref()),
            None => dialog,
        }
    }

    /// Диалог записи, открытый в папке предложенного файла.
    fn save_dialog(&self, suggested: &Path) -> rfd::FileDialog {
        let mut dialog = self.dialog();
        if let Some(folder) = suggested.parent().filter(|folder| folder.is_dir()) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(name) = suggested.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        dialog
    }
}

impl FilePicker for SystemFilePicker {
    fn waits_for_human(&self) -> bool {
        true
    }

    fn pick_project_to_open(&self) -> Option<PathBuf> {
        let known = [&[FILE_EXTENSION][..], &FORMER_FILE_EXTENSIONS].concat();
        self.dialog()
            .add_filter("Fasticreator project", &known)
            .pick_file()
    }

    fn pick_project_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.save_dialog(suggested)
            .add_filter("Fasticreator project", &[FILE_EXTENSION])
            .save_file()
            .map(with_project_extension)
    }

    fn pick_media_files(&self) -> Vec<PathBuf> {
        self.dialog()
            // Фильтр подсказывает привычные расширения; окончательный ответ даёт разбор.
            .add_filter(
                MEDIA_FILTER_NAME,
                &[
                    &MEDIA_EXTENSIONS[..],
                    &drawings::EXTENSIONS,
                    &table_desk::EXTENSIONS,
                    &template_shelf::EXTENSIONS,
                ]
                .concat(),
            )
            .add_filter("All files", &["*"])
            .pick_files()
            .unwrap_or_default()
    }

    fn pick_drawings(&self, choice: DrawingChoice) -> Vec<PathBuf> {
        let dialog = self
            .dialog()
            .add_filter("SVG drawings", &drawings::EXTENSIONS);
        match choice {
            DrawingChoice::One => dialog.pick_file().into_iter().collect(),
            DrawingChoice::Many => dialog.pick_files().unwrap_or_default(),
        }
    }

    fn pick_table_file(&self) -> Option<PathBuf> {
        self.dialog()
            .add_filter("Tables", &table_desk::EXTENSIONS)
            .pick_file()
    }

    fn pick_lut_file(&self) -> Option<PathBuf> {
        self.dialog()
            .add_filter("Color lookup table", &["cube"])
            .pick_file()
    }

    fn pick_font_file(&self) -> Option<PathBuf> {
        self.dialog()
            .add_filter("Fonts", &["ttf", "otf", "ttc", "otc"])
            .pick_file()
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        self.dialog().pick_folder()
    }

    fn pick_report_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.save_dialog(suggested).save_file()
    }

    fn pick_video_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.save_dialog(suggested).save_file()
    }

    fn pick_subtitles_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        self.save_dialog(suggested)
            .add_filter("Subtitles", &["srt"])
            .save_file()
    }
}

/// Дописывает расширение проекта, если его не набрали: иначе файл не найдёт диалог Open.
///
/// Когда файл с дописанным именем уже есть, имя остаётся как набрано: о замене того файла
/// диалог не спрашивал.
fn with_project_extension(chosen: PathBuf) -> PathBuf {
    let is_project = chosen.extension().is_some_and(|extension| {
        let known = std::iter::once(FILE_EXTENSION).chain(FORMER_FILE_EXTENSIONS);
        known
            .into_iter()
            .any(|own| extension.eq_ignore_ascii_case(own))
    });
    if is_project {
        return chosen;
    }
    let mut named = chosen.clone().into_os_string();
    named.push(format!(".{FILE_EXTENSION}"));
    let named = PathBuf::from(named);
    if named.exists() { chosen } else { named }
}

// Имя проекта, выведенное из имени файла: так шапка окна показывает открытый документ.
pub fn project_name_from_path(
    // Путь файла проекта.
    path: &Path,
) -> String {
    // Берём имя файла без расширения.
    let stem = path
        .file_stem()
        // Имя файла всегда есть у настоящего пути: для остальных случаев берём имя по умолчанию.
        .and_then(|stem| stem.to_str())
        // Пустое имя файла тоже не описывает проект.
        .filter(|stem| !stem.trim().is_empty());
    // Отдаём имя файла или имя по умолчанию без расширения.
    match stem {
        // Имя файла описывает проект.
        Some(stem) => stem.to_string(),
        // Названия нет: показываем имя по умолчанию.
        None => DEFAULT_FILE_NAME
            // Убираем расширение из имени по умолчанию.
            .trim_end_matches(&format!(".{FILE_EXTENSION}"))
            .to_string(),
    }
}

// Имя файла, которое предлагается при первом сохранении проекта.
pub fn suggested_file_name(
    // Имя проекта, показанное в шапке окна.
    project_name: &str,
) -> String {
    // Пустое имя проекта не годится для имени файла.
    let trimmed = project_name.trim();
    // Если имя не задано, предлагаем имя по умолчанию.
    if trimmed.is_empty() || trimmed == DEFAULT_FILE_NAME {
        // Имя файла по умолчанию.
        return DEFAULT_FILE_NAME.to_string();
    }
    // Собираем имя файла из имени проекта.
    format!("{trimmed}.{FILE_EXTENSION}")
}

// Тесты имени файла: имя проекта превращается в имя файла проекта.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;

    // Проверяем, что имя проекта выводится из имени файла.
    #[test]
    // Тест имени проекта по файлу.
    fn project_name_follows_the_file() {
        // Обычный файл даёт своё имя без расширения.
        assert_eq!(
            project_name_from_path(Path::new("/media/My Clip.fcreator")),
            "My Clip"
        );
        // Путь без имени файла даёт имя по умолчанию.
        assert_eq!(project_name_from_path(Path::new("/")), "Untitled");
    }

    /// Проект с прежним расширением сохраняется на своё место: второго файла рядом не появляется.
    #[test]
    fn a_former_extension_is_kept_and_a_missing_one_is_added() {
        let named = |name: &str| with_project_extension(PathBuf::from(name));
        for known in ["/x/Trip.fcreator", "/x/Trip.fcut", "/x/Trip.OCUT"] {
            assert_eq!(named(known), PathBuf::from(known));
        }
        for unknown in ["/x/Trip", "/x/Trip v1.2"] {
            assert_eq!(named(unknown), PathBuf::from(format!("{unknown}.fcreator")));
        }
    }

    // Проверяем, что имя проекта становится именем файла.
    #[test]
    // Тест имени файла по имени проекта.
    fn project_name_becomes_file_name() {
        // Обычное имя проекта получает расширение проекта.
        assert_eq!(suggested_file_name("Clip 12"), "Clip 12.fcreator");
        // Пустое имя заменяется именем по умолчанию.
        assert_eq!(suggested_file_name("   "), DEFAULT_FILE_NAME);
        // Имя по умолчанию не превращается в «Untitled.fcreator.fcreator».
        assert_eq!(
            suggested_file_name(DEFAULT_FILE_NAME),
            DEFAULT_FILE_NAME.to_string()
        );
    }
}
