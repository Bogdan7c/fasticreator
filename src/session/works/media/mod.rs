//! Файлы, звук и речь.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`captions`] | `captions.export`: субтитры файлом SRT |
//! | [`hear`] | `sound.hear`: волны, громкость и частоты файлов и инструментов |
//! | [`pages`] | `drawing.*`, `table.*`: рисунки и таблицы из файлов и слежение за ними |
pub mod captions;
#[cfg(test)]
pub mod fake;
mod files_input;
pub mod hear;
pub mod pages;

use super::service::{Of, Service};
pub use files_input::FilesInput;
use pages::{drawings::Drawings, importing::Importing, refreshing::Refreshing, tables::Tables};
use std::sync::Arc;

pub(super) fn all() -> Vec<Arc<dyn Service>> {
    vec![
        Arc::new(Of(captions::ExportCaptions)),
        Arc::new(Of(hear::Hear::default())),
        Arc::new(Of(Importing::<Drawings>::new())),
        Arc::new(Of(Refreshing::<Drawings>::new())),
        Arc::new(Of(Importing::<Tables>::new())),
        Arc::new(Of(Refreshing::<Tables>::new())),
    ]
}
