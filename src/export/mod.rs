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

pub(crate) use helper::run as run_helper;
pub(crate) use process::HelperProcess;
pub(crate) use protocol::HELPER_FLAG;
#[cfg(test)]
pub(crate) use queue::RunEvent;
#[cfg(test)]
pub(crate) use queue::fake;
pub(crate) use queue::{ExportJobId, ExportNews, ExportPhase, ExportQueue, ExportRunner};
pub(crate) use request::{
    ExportAudio, ExportFormat, ExportQuality, ExportRequest, ExportValidationError,
};
