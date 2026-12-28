//! Сообщения в кадрах WebSocket. Библиотека держит чтение и запись вместе, а потоков у разговора два, поэтому у каждого своя
//! половина над одним сокетом.
use crate::{
    limits::STRANGER_BYTES,
    patience::{Patience, Patient, Socket, Source, in_one_word},
    pipe::{Arrived, Ended, Incoming, Outgoing, Pipe, Stage, Waiting, malformed, read_message},
};
use protocol::ServerMessage;
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tungstenite::{
    Bytes, Error, Message, WebSocket,
    protocol::{Role, WebSocketConfig},
};

/// Сколько памяти под чтение брать заранее. Не настройка: длинное сообщение займёт своё само.
const READING_BUFFER: usize = 16 * 1024;

pub(super) fn config(largest_message_bytes: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .read_buffer_size(READING_BUFFER)
        // Кадр уходит одним обращением, сразу и целиком: на этом стоит [`Half`].
        .write_buffer_size(0)
        .max_message_size(Some(largest_message_bytes))
        .max_frame_size(Some(largest_message_bytes))
}

/// Половина сокета. Читает только одна из двух, а пишут обе: читающая сама отвечает на проверку связи и на прощание.
/// Библиотека отдаёт кадр одним вызовом, и замок держат на весь вызов: кадры двух потоков не перемешиваются.
pub(super) struct Half {
    from: Option<Patient<TcpStream>>,
    to: Arc<Mutex<TcpStream>>,
}

impl Half {
    pub fn reading(socket: TcpStream) -> io::Result<Self> {
        Ok(Self {
            to: Arc::new(Mutex::new(socket.twin()?)),
            from: Some(Patient::new(socket)),
        })
    }

    fn writing_twin(&self) -> Self {
        Self {
            from: None,
            to: Arc::clone(&self.to),
        }
    }

    pub fn wait(&mut self, patience: Patience) {
        if let Some(from) = &mut self.from {
            from.wait(patience);
        }
    }

    fn finish(&self) {
        let to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        // Отказ значит, что связи уже нет: говорить об этом некому.
        let _ = to.shut(Shutdown::Write);
    }
}

impl Read for Half {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        match &mut self.from {
            Some(from) => from.read(to),
            None => Err(ErrorKind::Unsupported.into()),
        }
    }
}

impl Write for Half {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        let mut to = self.to.lock().unwrap_or_else(PoisonError::into_inner);
        to.write_all(from).map_err(in_one_word)?;
        Ok(from.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn pipe(socket: WebSocket<Half>) -> Pipe {
    let writing = socket.get_ref().writing_twin();
    let writing = WebSocket::from_raw_socket(writing, Role::Server, Some(config(STRANGER_BYTES)));
    Pipe {
        incoming: Box::new(FramesIn {
            socket,
            is_greeted: false,
            has_asked: false,
        }),
        outgoing: Box::new(FramesOut(writing)),
        waiting: Waiting::Interruptible,
    }
}

struct FramesIn {
    socket: WebSocket<Half>,
    is_greeted: bool,
    /// У клиента спросили, на связи ли он, и с тех пор от него ничего не было.
    has_asked: bool,
}

impl Incoming for FramesIn {
    fn receive(&mut self) -> Result<Arrived, Ended> {
        loop {
            let message = match self.socket.read() {
                Ok(message) => message,
                Err(Error::Io(error)) if error.kind() == ErrorKind::TimedOut => {
                    self.ask_if_alive()?;
                    continue;
                }
                Err(error) => return Err(ended(&error)),
            };
            self.has_asked = false;
            match message {
                Message::Text(text) => return Ok(read_message(text.as_bytes())),
                Message::Binary(_) => {
                    return Ok(Arrived::Unreadable {
                        id: None,
                        refusal: Box::new(malformed("expected a text message")),
                    });
                }
                Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
                Message::Close(_) => {
                    // Ответное прощание уходит при следующем обращении к сокету.
                    let _ = self.socket.flush();
                    return Err(Ended::Finished);
                }
            }
        }
    }

    fn enter(&mut self, stage: Stage, largest_message_bytes: usize) {
        self.socket.set_config(|config| {
            config.max_message_size = Some(largest_message_bytes);
            config.max_frame_size = Some(largest_message_bytes);
        });
        self.socket.get_mut().wait(match stage {
            Stage::Greeting { until } => Patience::Until(until),
            Stage::Talking { silence, .. } => Patience::Each(silence),
        });
        self.is_greeted = matches!(stage, Stage::Talking { .. });
    }

    /// После прощания WebSocket писать уже нельзя: кто попрощался, тот ушёл.
    fn wait_until_gone(&mut self) -> bool {
        true
    }

    fn is_gone(&mut self) -> bool {
        let from = self.socket.get_mut().from.as_mut();
        from.is_some_and(Source::is_gone)
    }

    fn discard(&mut self, at_most: Duration) {
        let half = self.socket.get_mut();
        half.wait(Patience::Until(Instant::now() + at_most));
        let mut nowhere = [0; 4096];
        while half.read(&mut nowhere).is_ok_and(|count| count > 0) {}
    }
}

impl FramesIn {
    /// Срок вышел. Тому, кто ещё не представился, он был последним; своего спрашивают, на связи ли он.
    fn ask_if_alive(&mut self) -> Result<(), Ended> {
        if self.has_asked || !self.is_greeted {
            return Err(Ended::Late);
        }
        self.has_asked = true;
        let asked = self.socket.send(Message::Ping(Bytes::new()));
        asked.map_err(|_| Ended::Lost)
    }
}

fn ended(error: &Error) -> Ended {
    match error {
        Error::ConnectionClosed | Error::AlreadyClosed => Ended::Finished,
        Error::Capacity(tungstenite::error::CapacityError::MessageTooLong { max_size, .. }) => {
            Ended::TooLarge { most: *max_size }
        }
        _ => Ended::Lost,
    }
}

struct FramesOut(WebSocket<Half>);

impl Outgoing for FramesOut {
    fn send(&mut self, message: ServerMessage) -> Result<(), Ended> {
        let text = serde_json::to_string(&message).map_err(|_| Ended::Lost)?;
        let sent = self.0.send(Message::text(text));
        sent.map_err(|_| Ended::Lost)
    }

    fn finish(&mut self) {
        let _ = self.0.close(None);
        self.0.get_ref().finish();
    }
}
