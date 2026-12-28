//! Место за разговором для того, кого система впустила.
use crate::{
    book::{Call, Way},
    bytes,
    conversation::Conversation,
    door::{self, Shared},
    greeting::Trust,
    patience::Socket,
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode, ServerMessage, lines::write_line};
use std::{io, net::Shutdown, sync::Arc, time::Instant};

pub(super) fn seat(door: &Arc<Shared>, socket: impl Socket) {
    if let Err(error) = begin(door, socket) {
        eprintln!("С локальной программой не вышло поговорить: {error}");
    }
}

fn begin(door: &Arc<Shared>, mut socket: impl Socket) -> io::Result<()> {
    let limits = door.limits();
    let call = Call::new(bytes::hangup_of(&socket)?);
    let Ok(seat) = door.seat(Way::Local, call) else {
        // В буфер нового сокета короткая строка помещается целиком: ждать собеседника не придётся.
        let refusal = Refusal::new(RefusalCode::Busy).because(reasons::DOOR_CROWDED);
        write_line(&mut socket, &ServerMessage::Refused { id: None, refusal })?;
        return socket.shut(Shutdown::Both);
    };
    let pipe = bytes::over_socket(socket, limits.stalled_after)?;
    let conversation = Conversation {
        door: Arc::clone(door),
        seat,
        way: Way::Local,
        trust: Trust::Secret { page: None },
        until: Instant::now() + limits.greet_within,
    };
    door::start(conversation, pipe)
}
