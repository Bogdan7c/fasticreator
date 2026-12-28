//! Разговор внутри программы: сообщения переходят из потока в поток как есть, без перевода в текст.
use crate::pipe::{Arrived, Ended, Incoming, Outgoing, Pipe, Stage, Waiting};
use protocol::{ClientMessage, ServerMessage};
use std::{
    sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel},
    thread,
    time::{Duration, Instant},
};

/// Сколько сообщений лежит между потоками. Не настройка: событий ядро хранит столько, сколько велено, а здесь им нужна лишь
/// передышка.
const BETWEEN: usize = 16;

/// Как часто проверять, не появилось ли место у того, кто не читает.
const LOOK_AGAIN: Duration = Duration::from_millis(5);

/// Концы разговора, которые достаются клиенту.
#[derive(Debug)]
pub struct Inside {
    pub to_kernel: SyncSender<ClientMessage>,
    pub from_kernel: Receiver<ServerMessage>,
}

struct Taking(Receiver<ClientMessage>);

impl Incoming for Taking {
    fn receive(&mut self) -> Result<Arrived, Ended> {
        self.0
            .recv()
            .map(Arrived::Message)
            .map_err(|_| Ended::Finished)
    }

    /// Свой код сообщений не растягивает и в памяти программы лишнего не заводит.
    fn enter(&mut self, _: Stage, _: usize) {}

    fn discard(&mut self, _: Duration) {}
}

struct Giving {
    to: SyncSender<ServerMessage>,
    stalled_after: Duration,
}

impl Outgoing for Giving {
    fn send(&mut self, mut message: ServerMessage) -> Result<(), Ended> {
        let end = Instant::now() + self.stalled_after;
        loop {
            match self.to.try_send(message) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Disconnected(_)) => return Err(Ended::Lost),
                Err(TrySendError::Full(_)) if Instant::now() >= end => return Err(Ended::Lost),
                Err(TrySendError::Full(back)) => {
                    message = back;
                    thread::sleep(LOOK_AGAIN);
                }
            }
        }
    }

    fn finish(&mut self) {}
}

pub(crate) fn pair(stalled_after: Duration) -> (Inside, Pipe) {
    let (to_kernel, taking) = sync_channel(BETWEEN);
    let (giving, from_kernel) = sync_channel(BETWEEN);
    let pipe = Pipe {
        incoming: Box::new(Taking(taking)),
        outgoing: Box::new(Giving {
            to: giving,
            stalled_after,
        }),
        waiting: Waiting::UntilTheEnd,
    };
    let inside = Inside {
        to_kernel,
        from_kernel,
    };
    (inside, pipe)
}
