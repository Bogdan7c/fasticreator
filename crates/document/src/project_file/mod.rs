//! Файл проекта: версионированное описание документа, его чтение и запись.
//!
//! Границы слоя:
//! - формат файла — это контракт (`schema`), а не устройство модели: модель не знает о serde;
//! - кодирование и разбор — чистые преобразования (`write`, `read`) без обращения к диску;
//! - на диск файл попадает только через исполнителя записи (`atomic`), который умеет
//!   безопасно заменить прежний файл;
//! - состояние интерфейса, история правок, активный жест, сессии медиасервиса и кэши
//!   в файл не попадают: это не содержимое документа.
//!
//! Разбор проверяет файл целиком: имя формата, версию, значения, связи и занятые номера.
//! Пока проверка не пройдена до конца, документ приложения не меняется.

// Подмодуль атомарной записи: временный файл рядом с целевым и замена одним действием.
mod atomic;
mod belonging;
/// Строение проекта без слов человека.
mod blank;
mod charts;
mod compounds;
/// Счёт номеров в готовом файле.
mod counter;
// Подмодуль причин отказа чтения и записи.
/// Таблицы цвета.
mod effects;
mod error;
mod formats;
mod formulas;
/// Скопированный кусок монтажа.
mod fragment;
mod keyframes;
/// Значения ручек эффектов.
pub(crate) mod knobs;
/// Пометка «это копия».
mod label;
mod labels;
mod leads;
mod locks;
mod luts;
/// Какая работа в файле уже лежит.
mod marks;
/// Маски клипов и эффектов.
mod masks;
pub(crate) mod motions;
mod numbers;
mod outside;
/// Открытый файл: замок на нём и то, что мы в нём оставили.
mod own_file;
mod particles;
/// Отличия одной записи от другой.
mod patch;
/// Отпечаток файла.
mod print;
// Подмодуль разбора файла в документ.
mod read;
// Подмодуль схемы файла: имена полей и версия формата.
pub(crate) mod schema;
mod seen_cells;
// Подмодуль тестов файла проекта: собирается только для cargo test.
#[cfg(test)]
mod tests;
// Подмодуль кодирования документа в байты файла.
mod detail;
mod drawings;
mod music;
mod speed;
mod steadiness;
/// Документы, которые отличаются одним полем: для проверок.
#[cfg(any(test, feature = "test-support"))]
mod variations;
#[cfg(any(test, feature = "test-support"))]
pub use variations::{
    Changed, How, Variation, Variations, changed, relocate, relocated, variations,
};
mod tables;
pub(crate) mod text;
mod tracking;
/// Рабочие ветки рядом с проектом.
mod variants;
/// Вид окна рядом с документом.
mod view;
mod write;

// Отдаём наружу исполнителя записи и сохранение документа.
pub use atomic::{
    AtomicProjectWriter, Grounds, Over, ProjectWriter, SavedFile, WhileWanted, save_document,
    save_over,
};
pub use blank::{Blanked, Seed, blank};
pub use counter::{CounterError, InFile, raise_counter};
/// Язык правок сверяет с файлом эффекты, которых программа не знает.
pub use effects::as_opened;
// Отдаём наружу причины отказа при работе с файлом.
pub use error::{LoadError, WriteError};
pub use label::{
    CopyLabel, FileSays, Head, PreparedCopy, Unread, file_covers, file_says, reads_whole,
};
pub use locks::Locks;
pub use marks::{Opening, WorkMark, WorkMarks};
pub use own_file::{
    Consent, FileTrouble, LiesThere, NotStored, OwnFile, Removal, WriteRight, real_place,
};
pub use print::{FilePrint, Found as FoundFile};
// Отдаём наружу чтение проекта с диска.
pub use read::{LoadedProject, LostFile, load_document, unresolved_sources};
// Отдаём наружу имя файла по умолчанию и расширение файла проекта.
pub use schema::{DEFAULT_FILE_NAME, FILE_EXTENSION, FORMER_FILE_EXTENSIONS};
// Экспорт передаёт монтаж своему процессу в том же формате, что и файл проекта.
pub use fragment::{decode_fragment, encode_fragment};
pub use variants::{LAST_VARIANT, MAIN_VARIANT, MOST_VARIANTS, SavedVariant, Variants};
pub use write::{PreparedFile, ProjectRecord, encode};
pub use {numbers::Renumbering, read::decode, read::decode_renumbered};

/// Куски формата для личных полок: кривая, стиль титра и ручки эффекта лежат там теми же записями, что и
/// в проекте.
pub mod pieces {
    pub use super::{
        keyframes::{EasingFile, easing_file, easing_of},
        knobs::{KnobValuesFile, knob_values_file, knob_values_of},
        motions::{MotionKindFile, style_motions_file, style_motions_of},
        schema::TextStyleFile,
        text::{TextDesignFile, basic_file, design_file, style_of},
    };
}
