//! Настройки инструментов: что человек выбрал для кадра, приборов, деталей и записи рукой.
//!
//! О них знают и панели, и файл настроек. Поэтому здесь нет ни раскладки окна, ни чтения с диска: значения,
//! их обычный вид и пределы. Разделами файла их делает [`crate::workspace`].
mod detail;
mod drawings;
mod frame_formats;
mod frame_snap;
mod recording;
/// Расстановка цветовых приборов.
pub mod scopes;

pub use detail::DetailSettings;
pub use drawings::DrawingSettings;
pub use frame_formats::{FrameFormatSettings, KeepCare};
pub use frame_snap::FrameSnapSettings;
pub use recording::RecordingSettings;

/// Что владелец решил о файле.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyWish {
    /// Как у всех: по общему правилу.
    Automatic,
    Always,
    Never,
}
