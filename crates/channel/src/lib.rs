//! Дверь, через которую в редактор входят чужие программы: локальный канал, stdin/stdout и веб-канал.
//!
//! Правил ядра здесь нет. Канал решает только то, чего ядро знать не может: чьё это подключение, где кончается сообщение, и
//! сколько ждать собеседника. Всё остальное — права, повторы, события — отдано [`kernel::Session`].
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | [`pass`](Pass) | Кому открывают: отпечаток секрета коннектора и страницы, с которых ему можно стучаться |
//! | [`door`](Door) | Дверь целиком: пропуска, пределы, кто сейчас подключён |
//! | `greeting`, `conversation` | Приветствие и разговор — одни на все каналы |
//! | `book` | Учёт подключений: места, имена, обрыв снаружи |
//! | `turned` | Кого не пустили и почему |
//! | `renewal` | Прежде чем отказать, список пропусков перечитывают, но не чаще положенного |
//! | `pipe`, `patience` | Граница с каналом и сроки ожидания |
//! | `bytes`, `inside` | Строки поверх потока байтов; разговор внутри программы |
//! | `local`, `web` | Слушатели: сокет в личной папке и WebSocket на этом компьютере |
//!
//! **У подключения два потока.** Один читает и складывает просьбы, другой исполняет их по одной и пишет: сначала ответ, потом
//! события. Поэтому порядок ответов — порядок просьб, а событие о своей правке приходит после ответа на неё. Клиент, который
//! не читает, занимает только свой поток: ядро держит для него ограниченную очередь, а дверь через срок рвёт связь.
#![forbid(unsafe_code)]

mod book;
mod bytes;
mod conversation;
mod door;
mod greeting;
mod inside;
mod limits;
mod listener;
#[cfg(unix)]
mod local;
#[cfg(not(unix))]
#[path = "local_elsewhere.rs"]
mod local;
mod pass;
mod patience;
mod pipe;
mod record;
mod renewal;
mod turned;
mod web;

pub use book::{Connection, Way};
pub use door::Door;
pub use inside::Inside;
pub use limits::DoorLimits;
pub use listener::OpenError;
pub use local::{LocalDoor, LocalPlace};
pub use pass::{BadOrigin, BadPrint, Origin, Pass, SecretPrint};
pub use turned::{TurnedAway, Why};
pub use web::{Loopback, WebDoor, WebPlace};

/// Есть ли на этой системе локальный канал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalChannel {
    Here,
    NotOnThisSystem,
}

impl LocalChannel {
    /// Ответ для системы, под которую собрана программа.
    pub const OF_THIS_SYSTEM: Self = if cfg!(unix) {
        Self::Here
    } else {
        Self::NotOnThisSystem
    };
}
