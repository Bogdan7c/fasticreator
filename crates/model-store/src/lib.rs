//! Склад моделей: какие нейросети программа умеет скачать и какие уже лежат на диске.
//!
//! Файл с настоящим именем всегда цел: пока он качается, его имя кончается на `.part`, а
//! переименовывается он после сверки суммы.
mod catalogue;
mod download;
mod error;
mod store;

pub use catalogue::{Catalogue, Model, Purpose, RemoteFile, Terms};
pub use download::Download;
pub use error::{Result, StoreError};
pub use store::{Presence, Store};
