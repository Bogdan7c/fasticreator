//! Runtime-контракты воспроизведения; документ и его история остаются у editor.
//!
//! План не сериализуется и не содержит UI selection. Исполнители получают owned
//! снимок, поэтому последующие команды редактора не меняют уже принятый монтаж.
#![allow(dead_code)] // Подключение runtime-потребителей выполняется в следующих этапах.

pub mod adapter;
pub mod audio;
pub mod capabilities;
pub mod clock;
pub mod plan;
pub mod protocol;
pub mod scheduler;
pub mod seek;
pub mod simulated;
pub mod source_clock;
pub mod streaming;
pub mod time;
