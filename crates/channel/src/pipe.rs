//! Граница между разговором и каналом: что пришло, как ответить и как оборвать. Разговор один на все каналы.
use kernel::reasons;
use protocol::{ClientMessage, Refusal, RefusalCode, RequestId, ServerMessage, Value};
use std::time::{Duration, Instant};

/// Где сейчас разговор: от этого зависит, сколько ждать и как много позволено сказать.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Stage {
    /// Представляется.
    Greeting { until: Instant },
    Talking {
        stalled_after: Duration,
        silence: Duration,
    },
}

#[derive(Debug)]
pub(crate) enum Arrived {
    Message(ClientMessage),
    /// Где кончается сообщение, понятно, а само оно не на нашем языке. Номер просьбы назван, если его удалось найти.
    Unreadable {
        id: Option<RequestId>,
        refusal: Box<Refusal>,
    },
}

/// Почему сообщений больше не будет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Договорил и закончил сам. Ответов на сказанное он ещё ждёт.
    Finished,
    /// Связи нет.
    Lost,
    /// Не уложился в срок.
    Late,
    TooLarge {
        most: usize,
    },
}

pub(crate) trait Incoming: Send {
    /// Ждёт следующего сообщения.
    fn receive(&mut self) -> Result<Arrived, Ended>;

    /// Разговор перешёл дальше.
    fn enter(&mut self, stage: Stage, largest_message_bytes: usize);

    /// Говорить собеседник закончил, но мог ещё ждать ответов. Ждёт, пока он не уйдёт совсем или связь не оборвут с этой
    /// стороны. `false` — такого этот канал не узнаёт: у stdin и stdout концы разные.
    fn wait_until_gone(&mut self) -> bool {
        false
    }

    /// Ушёл ли собеседник совсем, хотя сказанное им ещё не дочитано. Не ждёт.
    fn is_gone(&mut self) -> bool {
        false
    }

    /// Дочитывает и выбрасывает: закрой связь раньше — и собеседник потерял бы последний ответ.
    fn discard(&mut self, at_most: Duration);
}

pub(crate) trait Outgoing: Send {
    fn send(&mut self, message: ServerMessage) -> Result<(), Ended>;

    /// Сказано всё.
    fn finish(&mut self);
}

/// Обрывает связь снаружи, из любого потока.
pub(crate) trait Hangup: Send + Sync {
    fn hang_up(&self);
}

/// Прервёт ли обрыв связи ожидание следующего сообщения.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Waiting {
    Interruptible,
    /// Чужой поток байтов прервать нечем: его читатель кончится, когда кончится поток.
    UntilTheEnd,
}

pub(crate) struct Pipe {
    pub incoming: Box<dyn Incoming>,
    pub outgoing: Box<dyn Outgoing>,
    pub waiting: Waiting,
}

pub(crate) fn read_message(text: &[u8]) -> Arrived {
    serde_json::from_slice(text).map_or_else(
        |error| {
            let sent: Option<Value> = serde_json::from_slice(text).ok();
            let id = sent.and_then(|sent| sent.get("id")?.as_u64());
            Arrived::Unreadable {
                id: id.map(RequestId),
                refusal: Box::new(malformed(&error.to_string())),
            }
        },
        Arrived::Message,
    )
}

/// `why` уходит только тому, кто прислал: в нём бывает кусок присланного.
pub(crate) fn malformed(why: &str) -> Refusal {
    Refusal::new(RefusalCode::Malformed)
        .because(reasons::MESSAGE_MALFORMED)
        .with("why", why)
}

pub(crate) fn too_large(most: usize) -> Refusal {
    Refusal::new(RefusalCode::OutOfRange)
        .because(reasons::MESSAGE_TOO_LARGE)
        .with("most_bytes", most)
}
