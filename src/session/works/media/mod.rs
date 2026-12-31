//! Файлы, звук и речь.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`hear`] | `sound.hear`: волны, громкость и частоты файлов и инструментов |
#[cfg(test)]
pub mod fake;
pub mod hear;

use super::service::{Of, Service};
use std::sync::Arc;

pub(super) fn all() -> Vec<Arc<dyn Service>> {
    vec![Arc::new(Of(hear::Hear::default()))]
}
