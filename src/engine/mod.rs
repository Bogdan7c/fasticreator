//! Мост между документом монтажа и медиадвижком.
//!
//! Движок (`media-engine`) не знает про документ и интерфейс, а документ — про FFmpeg.
//! Весь перевод одного в другое живёт здесь.
pub(crate) mod automation;
pub(crate) mod cache_care;
pub(crate) mod cache_folder;
mod copies_guide;
pub(crate) mod cutout_making;
pub(crate) mod cutouts;
pub(crate) mod detail_pace;
pub(crate) mod ears;
mod effect_past;
pub(crate) mod effect_permits;
mod effects;
pub(crate) mod face_finding;
#[cfg(test)]
pub(crate) mod fake;
pub(crate) mod file_paces;
pub(crate) mod format_trials;
pub(crate) mod frame_costs;
mod frame_look;
pub(crate) mod made_sounds;
mod masks;
pub(crate) mod models;
mod motion;
#[cfg(test)]
pub(crate) mod music_tests;
pub(crate) mod object_finding;
pub(crate) mod object_tracking;
mod parts;
pub(crate) mod plan;
pub(crate) mod playback;
pub(crate) mod provider;
pub(crate) mod recipe_check;
pub(crate) mod recorder;
pub(crate) mod refusal;
mod shapes;
pub(crate) mod shelves;
pub(crate) mod smooth_frames;
pub(crate) mod solids;
pub(crate) mod sound_graphs;
pub(crate) mod speech;
pub(crate) mod steady_making;
pub(crate) mod surface_finding;
mod timeline;
pub(crate) mod titles;
pub(crate) mod veil_making;
pub(crate) mod voice_cleaning;

/// Размеры нарисованного меряет документ, а окно спрашивает их там же, где и картинку.
pub(crate) use crate::model::ruler::{
    area_on_frame, drawn_points, frames_when_wrapped, heart_of_wall, one_copy_area, resting_area,
    shape_area, text_area, untouched_area, visible_area,
};
pub(crate) use frame_look::{FrameLook, ToolInput, Unapplied, layers_above};
pub(crate) use timeline::{TimelineBuilder, build_timeline, to_media_time, to_project_time};
