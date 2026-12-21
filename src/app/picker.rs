//! Выбор файла проекта: системный диалог и подставной выбор для тестов.
//!
//! Панели не открывают диалоги сами: путь выбирает приложение, а тесты подставляют
//! собственный выбор. Поэтому логика New/Open/Save As проверяется без окна выбора файла:
//! сам системный диалог headless-тестами не проверяется и помечен как ручная проверка.

// Импортируем путь файла проекта.
use std::path::{Path, PathBuf};

// Импортируем константы файла проекта: имя файла по умолчанию и его расширение.
use crate::project_file::{DEFAULT_FILE_NAME, FILE_EXTENSION, LEGACY_FILE_EXTENSION};

// Выбор файла проекта пользователем.
pub trait FilePicker {
    // Спрашиваем путь существующего проекта. `None` означает, что пользователь отказался.
    fn pick_project_to_open(&self) -> Option<PathBuf>;
    // Спрашиваем путь для сохранения проекта. `None` означает, что пользователь отказался.
    fn pick_project_to_save(&self, suggested_name: &str) -> Option<PathBuf>;
    // Спрашиваем файлы материала для импорта в библиотеку.
    //
    // Список, а не один файл: в оригинале материал ввозят пачкой. Пустой список означает,
    // что пользователь закрыл диалог, а не выбрал пустой набор.
    fn pick_media_files(&self) -> Vec<PathBuf>;
    // Спрашиваем файл таблицы цвета. `None` — диалог закрыт.
    fn pick_lut_file(&self) -> Option<PathBuf>;
    /// Куда записать готовое видео; системный диалог сам спросит о замене файла.
    fn pick_video_to_save(&self, suggested: &Path) -> Option<PathBuf>;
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

// Системный диалог рабочего стола: на Linux он работает через xdg-desktop-portal.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemFilePicker;

// Реализация системного выбора файла.
impl FilePicker for SystemFilePicker {
    // Открываем диалог выбора существующего проекта.
    fn pick_project_to_open(&self) -> Option<PathBuf> {
        // Собираем диалог с фильтром по расширению проекта.
        rfd::FileDialog::new()
            // Фильтр показывает файлы проектов, но не запрещает остальные: файл проверит разбор.
            .add_filter("Fasticut project", &[FILE_EXTENSION, LEGACY_FILE_EXTENSION])
            // Диалог ждёт выбора пользователя: это системное окно, а не наш кадр.
            .pick_file()
    }

    // Открываем диалог выбора пути для сохранения.
    fn pick_project_to_save(&self, suggested_name: &str) -> Option<PathBuf> {
        // Собираем диалог с предложенным именем файла.
        rfd::FileDialog::new()
            // Фильтр по расширению проекта.
            .add_filter("Fasticut project", &[FILE_EXTENSION])
            // Предлагаем имя: пользователю остаётся выбрать каталог.
            .set_file_name(suggested_name)
            // Диалог ждёт выбора пользователя.
            .save_file()
    }

    // Открываем диалог выбора файлов материала.
    fn pick_media_files(&self) -> Vec<PathBuf> {
        // Собираем диалог с фильтром по расширениям материала.
        rfd::FileDialog::new()
            // Фильтр подсказывает привычные расширения; окончательный ответ даёт разбор.
            .add_filter(MEDIA_FILTER_NAME, &MEDIA_EXTENSIONS)
            // Выбор нескольких файлов: библиотека принимает материал пачкой.
            .pick_files()
            // Закрытый диалог не приносит файлов.
            .unwrap_or_default()
    }

    fn pick_lut_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .add_filter("Color lookup table", &["cube"])
            .pick_file()
    }

    fn pick_video_to_save(&self, suggested: &Path) -> Option<PathBuf> {
        let mut dialog = rfd::FileDialog::new();
        if let Some(folder) = suggested.parent().filter(|folder| folder.is_dir()) {
            dialog = dialog.set_directory(folder);
        }
        if let Some(name) = suggested.file_name() {
            dialog = dialog.set_file_name(name.to_string_lossy());
        }
        dialog.save_file()
    }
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
            project_name_from_path(Path::new("/media/My Clip.fcut")),
            "My Clip"
        );
        // Путь без имени файла даёт имя по умолчанию.
        assert_eq!(project_name_from_path(Path::new("/")), "Untitled");
    }

    // Проверяем, что имя проекта становится именем файла.
    #[test]
    // Тест имени файла по имени проекта.
    fn project_name_becomes_file_name() {
        // Обычное имя проекта получает расширение проекта.
        assert_eq!(suggested_file_name("Clip 12"), "Clip 12.fcut");
        // Пустое имя заменяется именем по умолчанию.
        assert_eq!(suggested_file_name("   "), DEFAULT_FILE_NAME);
        // Имя по умолчанию не превращается в «Untitled.fcut.fcut».
        assert_eq!(
            suggested_file_name(DEFAULT_FILE_NAME),
            DEFAULT_FILE_NAME.to_string()
        );
    }
}
