//! Экспорт монтажа в видеофайл.
//!
//! Кодирует отдельный процесс-помощник: та же программа, запущенная с ключом [`HELPER_FLAG`].
//! Причина в драйвере: в процессе, который уже декодировал видео, кодер подвешивает видеоблок
//! Radeon 780M, а после сброса видеоблока драйвер завершает весь процесс. Так вместе с экспортом
//! пропал бы и несохранённый монтаж.
//!
//! - [`request`] — что записать и куда; проверка до запуска.
//! - [`queue`] — очередь задач и снимки монтажа. Кто именно кодирует, она не знает.
//! - [`process`] — сторона редактора: запуск помощника, отмена, уборка после падения.
//! - [`helper`] — сторона помощника: сборка монтажа и вызов движка.
//! - [`protocol`] — задание, с которым помощника запускают.
mod helper;
mod process;
mod protocol;
mod queue;
mod request;

pub use helper::run as run_helper;
pub use process::HelperProcess;
pub use protocol::HELPER_FLAG;
#[cfg(any(test, feature = "test-support"))]
pub use queue::RunEvent;
#[cfg(any(test, feature = "test-support"))]
pub use queue::fake;
pub use queue::{ExportJobId, ExportNews, ExportPhase, ExportQueue, ExportRunner};
pub use request::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, ExportValidationError};
