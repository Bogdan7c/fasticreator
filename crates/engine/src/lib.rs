//! Движок редактора: из документа монтажа собирает то, что показывают, слышат и пишут в файл.
//!
//! Видео и звук разбирает и рисует `media-engine`, но он не знает про документ, а документ — про FFmpeg и видеокарту. Весь
//! перевод одного в другое живёт здесь.
//!
//! | Модули | За что отвечают |
//! | --- | --- |
//! | [`plan`], `timeline` | Неизменяемый снимок монтажа и он же на языке `media-engine` |
//! | [`playback`] | Проигрыватель, каким его видит окно |
//! | [`solids`] | Физика: тела, верёвки, ткань, разломы, жидкости и дым |
//! | [`shelves`] | Полки готового в кеше и как человек просил улучшать кадры |
//! | [`answering`] | Ответ из чужого потока тому, кто спит |
//! | [`media`], [`provider`] | Разбор файлов, миниатюры и волны в фоне |
//! | [`export`], [`cache_making`], [`effect_trial`] | Работа, которой нужен отдельный процесс: ролик, кадры впрок, проба эффекта |
//! | [`ahead`] | Чего не хватает впрок и в каком порядке это нужно |
//! | [`ports`] | Кадр, звук, видео и диагностика для клиентов ядра |
//! | [`black_box`] | Память программы о своих последних минутах |
//!
//! Окна, его библиотек и файлов настроек крейт не знает: настройки ему передают, а место кеша говорит программа
//! ([`cache_folder::choose_cache_home`]).
/// Собран ли движок для проверок. Такой программе личное и общее человека ни к чему.
pub const IS_BUILT_FOR_CHECKS: bool = cfg!(any(test, feature = "test-support"));

pub mod ahead;
pub mod answering;
pub mod automation;
pub mod black_box;
pub mod broken_physics;
pub mod cache_care;
pub mod cache_folder;
pub mod cache_gate;
pub mod cache_kind;
pub mod cache_making;
pub mod coder;
mod copies_guide;
pub mod cutouts;
pub mod detail_pace;
pub mod ears;
mod effect_past;
pub mod effect_permits;
pub mod effect_trial;
mod effects;
pub mod export;
pub mod face_finding;
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, clippy::expect_used, reason = "это часть тестов")]
pub mod fake;
pub mod file_paces;
pub mod format_trials;
pub mod frame_costs;
mod frame_look;
/// Язык, которым помощники рассказывают о работе.
pub mod helper_channel;
pub mod helpers;
pub mod journal;
pub mod made_sounds;
/// Какие маски и накидки показывает монтаж и что из них уже есть.
pub mod mask_making;
mod masks;
pub mod media;
pub mod models;
mod motion;
#[cfg(test)]
mod music_tests;
pub mod object_finding;
pub mod object_tracking;
mod parts;
pub mod plan;
pub mod playback;
pub mod ports;
pub mod provider;
pub mod recipe_check;
pub mod recorder;
pub mod refusal;
mod shapes;
pub mod shelves;
pub mod smooth_frames;
pub mod solids;
/// «Сбалансировать звук»: расчёт в своём потоке.
pub mod sound_balance;
pub mod sound_graphs;
pub mod speech;
/// Речь монтажа: слова на своих местах и паузы между ними.
pub mod spoken;
pub mod steady_making;
pub mod surface_finding;
/// Средства тестов: в обычной сборке их нет.
#[cfg(any(test, feature = "test-support"))]
pub mod test_program;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
mod timeline;
pub mod titles;
pub mod voice_cleaning;
pub mod whole_montage;

// Документ живёт своим крейтом, а зовут его части по-прежнему `crate::model::…`.
use document::{atomic_file, editor, model, project_file};

/// Размеры нарисованного меряет документ, а окно спрашивает их там же, где и картинку.
pub use crate::model::ruler::{
    area_on_frame, drawn_points, frames_when_wrapped, heart_of_wall, laid_area, one_copy_area,
    resting_area, shape_area, text_area, untouched_area, visible_area,
};
pub use frame_look::{FrameLook, ToolInput, Unapplied, layers_above};
pub use timeline::{TimelineBuilder, build_timeline, to_media_time, to_project_time};
