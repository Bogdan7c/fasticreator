//! Работа впрок, которой нужен отдельный процесс: достроенные края кадров и подготовка к экспорту.
//!
//! Отдельный он по той же причине, что и экспорт: кодер работает без сбоев только в свежем процессе,
//! где до него не закрывали декодеров. Поэтому одно задание — один процесс.
//!
//! - [`task`] — что сделать; одна строка JSON в stdin помощника.
//! - [`helper`] — сторона помощника.
//! - [`frames`] — готовые кадры монтажа и их цена.
//! - [`needs`] — чего монтажу не хватает.
//! - [`process`] — сторона того, кто просит: ведёт помощника, просит подождать, останавливает.
//! - [`background`] — те же задания без ожидания: их просит окно.
mod background;
#[cfg(test)]
mod cost_tests;
mod frames;
mod helper;
mod needs;
mod process;
#[cfg(test)]
pub(crate) mod same_as_window_tests;
mod task;

#[cfg(test)]
pub(crate) use background::fake;
pub(crate) use background::{CacheEvent, CacheMaker, CacheRun, ProcessMaker};
pub(crate) use helper::run as run_helper;
pub(crate) use needs::lacks_masks;
pub(crate) use process::{Control, Stop, make};
pub(crate) use task::{CacheTask, FramesShelf, FramesTask, OpenMontage, ProxiesInUse, WeighTask};

/// Ключ запуска программы в роли помощника.
pub(crate) const HELPER_FLAG: &str = "--cache-helper";
