//! Настройки инструментов: что человек выбрал для кадра, приборов, деталей и записи рукой.
//!
//! О них знают и панели, и файл настроек. Поэтому здесь нет ни раскладки окна, ни чтения с диска: значения,
//! их обычный вид, пределы и описание ([`described`]). Разделами файла их делает [`crate::workspace`].
pub mod described;
mod detail;
mod drawings;
mod frame_formats;
mod frame_snap;
pub mod kind;
mod pages;
mod recording;
/// Расстановка цветовых приборов.
pub mod scopes;
pub mod touched;
pub mod tree;
mod unsaved_work;
mod voice;

pub use detail::DetailSettings;
pub use drawings::DrawingSettings;
pub use frame_formats::{FrameFormatSettings, KeepCare};
pub use frame_snap::FrameSnapSettings;
pub use pages::SettingsPage;
pub use recording::RecordingSettings;
pub use unsaved_work::UnsavedWorkSettings;
pub use voice::VoiceSettings;

/// Что владелец решил о файле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyWish {
    /// Как у всех: по общему правилу.
    Automatic,
    Always,
    Never,
}
