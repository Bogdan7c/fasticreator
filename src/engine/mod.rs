//! Мост между документом монтажа и медиадвижком.
//!
//! Движок (`media-engine`) не знает про документ и интерфейс, а документ — про FFmpeg.
//! Весь перевод одного в другое живёт здесь.
pub(crate) mod automation;
mod cache_folder;
mod effects;
#[cfg(test)]
pub(crate) mod fake;
mod masks;
pub(crate) mod plan;
pub(crate) mod playback;
pub(crate) mod provider;
pub(crate) mod recorder;
pub(crate) mod speech;
mod timeline;
pub(crate) mod titles;
pub(crate) mod voice_cleaning;

pub(crate) use media_engine::render::check_lut_file;

pub(crate) use timeline::{TimelineBuilder, build_timeline, to_media_time, to_project_time};
