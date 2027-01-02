//! Экспорт монтажа в видеофайл.
//!
//! Кодирует отдельный процесс-помощник: та же программа, запущенная с ключом [`HELPER_FLAG`].
//! Причина в драйвере: в процессе, который уже декодировал видео, кодер подвешивает видеоблок
//! Radeon 780M, а после сброса видеоблока драйвер завершает весь процесс. Так вместе с экспортом
//! пропал бы и несохранённый монтаж.
//!
//! - [`request`] — что записать и куда; проверка до запуска.
//! - [`queue`] — очередь задач и снимки монтажа. Кто именно кодирует, она не знает.
//! - [`desk`] — эта очередь для нескольких хозяев: окна и клиентов ядра.
//! - [`process`] — сторона редактора: запуск помощника, отмена, уборка после падения.
//! - [`helper`] — сторона помощника: сборка монтажа и вызов движка.
//! - [`protocol`] — задание, с которым помощника запускают.
//! - [`shortfall`] — клипы, которые вышли в файл без улучшения.
mod desk;
mod helper;
mod process;
mod protocol;
mod queue;
mod request;
mod shortfall;

pub use crate::helper_channel::Unimproved;
pub(crate) use desk::Enlisted;
pub use desk::ExportDesk;
pub use helper::run as run_helper;
pub use process::{HELPER_LEAVES_WITHIN, HelperProcess};
pub use protocol::HELPER_FLAG;
#[cfg(any(test, feature = "test-support"))]
pub use queue::RunEvent;
#[cfg(any(test, feature = "test-support"))]
pub use queue::fake;
pub(crate) use queue::{Attempt, ExportSnapshot, NotEnlisted};
pub use queue::{ExportJobId, ExportNews, ExportPhase, ExportQueue, ExportRunner, LateCancel};
pub(crate) use request::stands_on;
pub use request::{ExportAudio, ExportFormat, ExportQuality, ExportRequest, ExportValidationError};

pub(crate) use helper::lost_media;
pub(crate) use request::{ExportCodec, NoSuchFormat};
