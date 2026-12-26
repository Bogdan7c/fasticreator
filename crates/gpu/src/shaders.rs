//! Тексты шейдеров. Обычно они вшиты в программу; при работе над эффектом их можно читать из
//! папки и менять на ходу. Ошибка в тексте не ломает картинку: остаётся прежняя версия.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

/// Чаще смотреть на диск незачем: глаз разницы не заметит.
const CHECK_EVERY: Duration = Duration::from_millis(250);

/// Шейдер, вшитый в программу.
#[derive(Clone, Copy, Debug)]
pub struct EmbeddedShader {
    /// Имя файла в папке шейдеров.
    pub file: &'static str,
    pub text: &'static str,
}

/// Откуда брать тексты.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ShaderOrigin {
    #[default]
    Embedded,
    /// Файлы из папки; отсутствующий заменяется вшитым.
    Folder(PathBuf),
}

impl ShaderOrigin {
    /// Имя переменной окружения с папкой шейдеров.
    pub const VARIABLE: &str = "FASTICREATOR_SHADERS";

    pub fn from_environment() -> Self {
        std::env::var_os(Self::VARIABLE)
            .filter(|folder| !folder.is_empty())
            .map_or(Self::Embedded, |folder| Self::Folder(folder.into()))
    }
}

/// Следит за текстами шейдеров.
pub struct ShaderTexts {
    origin: ShaderOrigin,
    loaded: HashMap<&'static str, Loaded>,
    checked: Option<Instant>,
}

struct Loaded {
    text: String,
    changed: Option<SystemTime>,
}

impl ShaderTexts {
    pub fn new(origin: ShaderOrigin) -> Self {
        Self {
            origin,
            loaded: HashMap::new(),
            checked: None,
        }
    }

    /// Могут ли тексты измениться, пока программа работает.
    pub fn may_change(&self) -> bool {
        matches!(self.origin, ShaderOrigin::Folder(_))
    }

    /// Нынешний текст шейдера.
    pub fn text(&mut self, shader: EmbeddedShader) -> &str {
        let origin = &self.origin;
        &self
            .loaded
            .entry(shader.file)
            .or_insert_with(|| match origin {
                ShaderOrigin::Embedded => Loaded {
                    text: shader.text.to_owned(),
                    changed: None,
                },
                ShaderOrigin::Folder(folder) => read(&folder.join(shader.file), shader.text),
            })
            .text
    }

    /// Перечитывает изменённые файлы и называет их. Для вшитых шейдеров всегда пусто.
    pub fn take_changes(&mut self, now: Instant) -> Vec<&'static str> {
        let ShaderOrigin::Folder(folder) = &self.origin else {
            return Vec::new();
        };
        if self
            .checked
            .is_some_and(|checked| now.saturating_duration_since(checked) < CHECK_EVERY)
        {
            return Vec::new();
        }
        self.checked = Some(now);
        let mut changes = Vec::new();
        for (file, loaded) in &mut self.loaded {
            let path = folder.join(file);
            let changed = modified(&path);
            // Редактор текста на миг убирает файл при сохранении: ждём, пока он вернётся.
            if changed.is_none() || changed == loaded.changed {
                continue;
            }
            *loaded = read(&path, &loaded.text);
            changes.push(*file);
        }
        changes
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|file| file.modified())
        .ok()
}

fn read(path: &Path, fallback: &str) -> Loaded {
    // Время берём до чтения: запись посреди него даст ещё одну проверку, а не потерю.
    let changed = modified(path);
    match std::fs::read_to_string(path) {
        Ok(text) => Loaded { text, changed },
        Err(error) => {
            eprintln!("Шейдер {} не прочитан: {error}", path.display());
            Loaded {
                text: fallback.to_owned(),
                changed,
            }
        }
    }
}
