//! Чем кончается неудача. Каждая — своя: по ней видно, сделано ли дело и есть ли смысл повторить.
use protocol::{OperationId, Refusal};
use serde_json::Value;
use std::{fmt, io};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Ядро отказало. Ничего не сделано, причина и подробности внутри.
    #[error("the editor refused: {}", Words(.0))]
    Refused(Box<Refusal>),
    /// Подключиться не вышло: редактор не запущен или дверь в него закрыта.
    #[error("cannot reach the editor")]
    Unreachable(#[source] io::Error),
    /// Связь оборвалась, и вернуть её за отведённый срок не удалось. Дошла ли просьба, неизвестно.
    #[error("the connection is lost")]
    Disconnected,
    /// Связь вернулась, но ядро этого клиента уже не помнит, и выполнена ли операция, не скажет никто. Состояние надо
    /// перечитать.
    #[error("the editor no longer remembers this client: the outcome of {operation} is unknown")]
    OutcomeUnknown { operation: OperationId },
    /// Ответа не было дольше [`Settings::answer_within`](crate::Settings::answer_within). Исполнена ли просьба, неизвестно.
    /// Повторить правку можно тем же [`Edit`](crate::Edit): второй раз она не применится. О любой другой просьбе надо
    /// перечитать состояние.
    #[error("no answer in time")]
    TooLate,
    /// Разговор закончили сами: [`Client::close`](crate::Client::close).
    #[error("this client is closed")]
    Closed,
    /// Редактор ответил не тем, чего ждут от такой просьбы.
    #[error("the editor answered with something else")]
    Unexpected,
    /// Байты кадра или звука не сошлись с тем, что обещала аренда: другое место, другой размер, оборванный отсчёт. Половина
    /// картинки ответом не бывает.
    #[error("the bytes do not match what the lease promised")]
    Mismatched,
}

impl Error {
    /// Отказ ядра, если это он.
    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused(refusal) => Some(refusal),
            _ => None,
        }
    }

    /// Имя причины отказа: «right.not_granted».
    pub fn reason(&self) -> Option<&str> {
        self.refusal()?.reason.as_deref()
    }
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(Box::new(refusal))
    }
}

/// Код и причина отказа теми же словами, что на канале.
struct Words<'a>(&'a Refusal);

impl fmt::Display for Words<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let refusal = self.0;
        match serde_json::to_value(refusal.code) {
            Ok(Value::String(code)) => out.write_str(&code)?,
            _ => write!(out, "{:?}", refusal.code)?,
        }
        if let Some(reason) = &refusal.reason {
            write!(out, " ({reason})")?;
        }
        if let Some(field) = &refusal.field {
            write!(out, " in {field}")?;
        }
        Ok(())
    }
}
