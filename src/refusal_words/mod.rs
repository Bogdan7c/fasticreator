//! Английские слова к причинам отказа: общий словарь окна и запуска без окна.
//!
//! Документ, движок и помощники отдают причину значением, а не строкой. Словами её делает тот, кто
//! показывает, и словарь у показывающих один: окно и сборка сценария говорят об одном отказе одинаково.
//! Окна модуль не знает. Слова, которые нужны только окну, лежат в `ui::notices`.
mod core;
mod engine;
mod files;
mod media;
mod montage;
mod objects;
mod variants;
mod works;

pub(crate) use self::core::{core_refusal_text, refused_text};
pub(crate) use engine::{engine_error_text, helper_failure_text};
pub(crate) use files::{load_error_text, not_kept_text, write_error_text};
pub(crate) use media::{file_trouble_text, not_imported_text, subtitles_not_saved_text};
pub(crate) use montage::{
    clip_error_text, command_error_text, compound_error_text, place_gone_text,
};
#[expect(
    unused_imports,
    reason = "эти слова нужны панели веток: рисуют её следующим шагом"
)]
pub(crate) use variants::{not_reverted_text, not_taken_text};
pub(crate) use works::{not_relinked_text, relinked_meanwhile_text, size_text, work_refusal_text};
