//! Веб-канал: WebSocket по HTTP, только с этого же компьютера.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `entry` | Кого пускают до первого сообщения: адрес, имя хоста, страница |
//! | `frames` | Сообщения в кадрах WebSocket, проверка связи, предел размера |
mod entry;
mod frames;

use crate::{
    book::{Call, Way},
    bytes,
    conversation::Conversation,
    door::{self, Shared},
    greeting::Trust,
    listener::{Listening, OpenError},
};
use std::{
    io::{self, ErrorKind, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Свой адрес этого компьютера. Другого дверь слушать не умеет: снаружи к редактору не подключиться.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Loopback {
    #[default]
    V4,
    V6,
}

impl From<Loopback> for IpAddr {
    fn from(address: Loopback) -> Self {
        match address {
            Loopback::V4 => Ipv4Addr::LOCALHOST.into(),
            Loopback::V6 => Ipv6Addr::LOCALHOST.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WebPlace {
    pub address: Loopback,
    /// Ноль — любой свободный.
    pub port: u16,
}

/// Открытый веб-канал. Отпустили — порт свободен, а пришедшие через него отключены.
pub struct WebDoor {
    /// Слушатель кончается раньше, чем рвут связи: иначе успел бы войти ещё один.
    listening: Option<Listening>,
    address: SocketAddr,
    door: Arc<Shared>,
}

impl WebDoor {
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for WebDoor {
    fn drop(&mut self) {
        self.listening = None;
        self.door.book().end_way(Way::Web);
    }
}

pub(crate) fn open(door: &Arc<Shared>, place: WebPlace) -> Result<WebDoor, OpenError> {
    let listener = TcpListener::bind((IpAddr::from(place.address), place.port));
    let listener = listener.map_err(|error| match error.kind() {
        ErrorKind::AddrInUse => OpenError::Taken,
        _ => OpenError::Io(error),
    })?;
    let address = listener.local_addr()?;
    let guests = Arc::clone(door);
    let accept = move |is_over: &AtomicBool| {
        let (socket, _) = listener.accept()?;
        if !is_over.load(Ordering::Acquire) {
            welcome(&guests, socket, address.port());
        }
        Ok(())
    };
    let knock = move || TcpStream::connect(address).is_ok();
    Ok(WebDoor {
        listening: Some(Listening::start(Way::Web, accept, knock)?),
        address,
        door: Arc::clone(door),
    })
}

fn welcome(door: &Arc<Shared>, socket: TcpStream, port: u16) {
    if let Err(error) = seat(door, socket, port) {
        eprintln!("С веб-клиентом не вышло поговорить: {error}");
    }
}

fn seat(door: &Arc<Shared>, mut socket: TcpStream, port: u16) -> io::Result<()> {
    socket.set_nodelay(true)?;
    let call = Call::new(bytes::hangup_of(&socket)?);
    let Ok(seat) = door.seat(Way::Web, call) else {
        // В буфер нового сокета короткий ответ помещается целиком: ждать собеседника не придётся.
        socket.write_all(entry::CROWDED)?;
        return socket.shutdown(Shutdown::Both);
    };
    let door = Arc::clone(door);
    // Срок один на рукопожатие и на приветствие.
    let until = Instant::now() + door.limits().greet_within;
    // Запрос HTTP читают уже в потоке разговора: принимающий поток не ждёт никого.
    let holding = move || {
        let Some((page, pipe)) = entry::shake_hands(&door, socket, (port, until)) else {
            return;
        };
        seat.came_from(page.clone());
        let conversation = Conversation {
            door,
            seat,
            way: Way::Web,
            trust: Trust::Secret { page },
            until,
        };
        conversation.hold(pipe);
    };
    door::spawn(holding)
}
