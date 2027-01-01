//! Работа впрок, которой нужен отдельный процесс: достроенные края кадров и подготовка к экспорту.
//!
//! Отдельный он по той же причине, что и экспорт: кодер работает без сбоев только в свежем процессе,
//! где до него не закрывали декодеров. Поэтому одно задание — один процесс. Готовые кадры отрезка — тоже одно
//! задание: кусков в нём много, а кодер один, его открывают раньше первого декодера и закрывают последним.
//!
//! - [`task`] — что сделать; одна строка JSON в stdin помощника.
//! - [`helper`] — сторона помощника.
//! - [`frames`] — готовые кадры монтажа и их цена.
//! - [`trials`] — пробы записи и чтения.
//! - [`needs`] — чего монтажу не хватает.
//! - [`process`] — сторона того, кто просит: ведёт помощника, просит подождать, останавливает.
//! - [`background`] — те же задания без ожидания: их просит окно.
mod background;
#[cfg(test)]
mod cost_tests;
#[cfg(test)]
mod fall_cost_tests;
mod frames;
mod helper;
mod needs;
mod process;
#[cfg(test)]
pub(crate) mod same_as_window_tests;
mod task;
mod trials;

#[cfg(any(test, feature = "test-support"))]
pub use background::fake;
pub use background::{CacheEvent, CacheMaker, CacheRun, ProcessMaker};
pub use helper::run as run_helper;
pub(crate) use needs::lacks_masks;
pub use process::{Control, Helper, Minder, Stop, Wish, make};
pub use task::{CacheTask, FramesTask, OpenMontage, ProxiesInUse, WeighTask};

/// Ключ запуска программы в роли помощника.
pub const HELPER_FLAG: &str = "--cache-helper";
