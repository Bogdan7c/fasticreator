//! Мост между документом монтажа и медиадвижком.
//!
//! Движок (`media-engine`) не знает про документ и интерфейс, а документ — про FFmpeg.
//! Весь перевод одного в другое живёт здесь.
pub(crate) mod automation;
pub(crate) mod cache_care;
pub(crate) mod cache_folder;
mod clip_area;
mod copies_guide;
mod copy_waves;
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
mod fit;
pub(crate) mod format_trials;
pub(crate) mod frame_costs;
mod frame_look;
mod letter_measures;
mod masks;
pub(crate) mod models;
mod motion;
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
pub(crate) mod speech;
pub(crate) mod steady_making;
pub(crate) mod surface_finding;
mod timeline;
pub(crate) mod titles;
pub(crate) mod veil_making;
pub(crate) mod voice_cleaning;

pub(crate) use clip_area::{
    area_on_frame, content_on_frame, drawn_area, drawn_points, heart_of_wall, one_copy_area,
    resting_area, untouched_area, visible_area,
};
pub(crate) use fit::{frames_when_wrapped, shape_area, text_area};
pub(crate) use frame_look::{FrameLook, ToolInput, Unapplied, layers_above};
pub(crate) use timeline::{TimelineBuilder, build_timeline, to_media_time, to_project_time};
pub(crate) use titles::{letters_area, squeeze_of, widest_word};
