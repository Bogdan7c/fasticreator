//! Граница с каналом. Библиотеке всё равно, как едут сообщения: ей нужны три конца связи и способ завести её заново.
mod bytes;
mod inside;
mod launch;
#[cfg(unix)]
mod local;
#[cfg(not(unix))]
#[path = "local_elsewhere.rs"]
mod local;
mod web;

pub use bytes::over_bytes;
pub use inside::over_channels;
pub use launch::Launch;
pub use local::Local;
pub use web::Web;

use protocol::{ClientMessage, ServerMessage};
use std::io;

/// Больше этого ответ не читают: память кончается у клиента, а не у ядра. Не настройка: страницы ядра на порядки меньше.
const LARGEST_ANSWER_BYTES: usize = 256 << 20;

/// Умеет подключиться. Зовут не один раз: после обрыва тем же способом связь заводят снова.
pub trait Dial: Send + Sync {
    fn dial(&self) -> io::Result<Line>;
}

impl<F: Fn() -> io::Result<Line> + Send + Sync> Dial for F {
    fn dial(&self) -> io::Result<Line> {
        self()
    }
}

/// Одна связь.
pub struct Line {
    pub outgoing: Box<dyn Outgoing>,
    pub incoming: Box<dyn Incoming>,
    /// Рвёт связь из другого потока.
    pub hangup: Box<dyn Hangup>,
}

pub trait Outgoing: Send {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent>;

    /// Предел, который назвало ядро. Больше него сообщение не отправляют: связь после такого рвётся.
    fn set_largest_message(&mut self, bytes: u64) {
        let _ = bytes;
    }
}

#[derive(Debug)]
pub enum NotSent {
    /// Сообщение больше предела. Связь цела.
    TooLarge {
        bytes: u64,
        most: u64,
    },
    Lost,
}

pub trait Incoming: Send {
    /// Ждёт сообщения, сколько понадобится. `None` — собеседник закончил.
    fn receive(&mut self) -> io::Result<Option<ServerMessage>>;
}

pub trait Hangup: Send + Sync {
    fn hang_up(&self);
}
