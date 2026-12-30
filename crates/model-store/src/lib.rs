//! Склад моделей: какие нейросети программа умеет скачать и какие уже лежат на диске.
//!
//! Файл с настоящим именем всегда цел: пока он качается, его имя кончается на `.part`. Само скачивание настоящего имени никому не даёт:
//! сверенное ждёт в [`Fetched`], пока тот, кто заказывал, не скажет, что оно ещё нужно.
mod catalogue;
mod download;
mod error;
mod store;

pub use catalogue::{Catalogue, Model, Purpose, RemoteFile, Terms};
pub use download::{Download, Fetched};
pub use error::{Result, StoreError};
pub use store::{Presence, Store};
