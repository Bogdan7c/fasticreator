//! Разговор внутри программы: сообщения переходят между потоками как есть.
use super::{Hangup, Incoming, Line, NotSent, Outgoing};
use protocol::{ClientMessage, ServerMessage};
use std::{
    io,
    sync::mpsc::{Receiver, SyncSender},
};

/// Связь поверх двух очередей. Другой их конец держит тот, кто впустил этого клиента.
pub fn over_channels(to: SyncSender<ClientMessage>, from: Receiver<ServerMessage>) -> Line {
    Line {
        outgoing: Box::new(Giving(to)),
        incoming: Box::new(Taking(from)),
        // Ядро узнаёт о конце, когда отпускают `outgoing`, и отпускает свой конец в ответ.
        hangup: Box::new(Nothing),
    }
}

struct Giving(SyncSender<ClientMessage>);

impl Outgoing for Giving {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        self.0.send(message.clone()).map_err(|_| NotSent::Lost)
    }
}

struct Taking(Receiver<ServerMessage>);

impl Incoming for Taking {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        Ok(self.0.recv().ok())
    }
}

struct Nothing;

impl Hangup for Nothing {
    fn hang_up(&self) {}
}
