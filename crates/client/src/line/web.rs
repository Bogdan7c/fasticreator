//! Веб-канал: WebSocket на этом же компьютере.
use super::{Dial, Hangup, Incoming, LARGEST_ANSWER_BYTES, Line, NotSent, Outgoing, bytes::within};
use protocol::{ClientMessage, ServerMessage};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, SocketAddr, TcpStream},
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tungstenite::{
    Error, HandshakeError, Message, WebSocket,
    protocol::{Role, WebSocketConfig},
};

/// Сколько ждать рукопожатия. Не настройка: редактор на этом же компьютере отвечает сразу или не отвечает вовсе.
const SHAKE_HANDS_WITHIN: Duration = Duration::from_secs(5);

/// Адрес веб-канала из настроек редактора.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Web(SocketAddr);

impl Web {
    pub fn at(address: SocketAddr) -> Self {
        Self(address)
    }
}

impl Dial for Web {
    fn dial(&self) -> io::Result<Line> {
        let socket = TcpStream::connect_timeout(&self.0, SHAKE_HANDS_WITHIN)?;
        unless_gone(socket.set_nodelay(true))?;
        unless_gone(socket.set_read_timeout(Some(SHAKE_HANDS_WITHIN)))?;
        let hangup = Socket(socket.try_clone()?);
        let half = Half::reading(socket)?;
        let address = format!("ws://{}/", self.0);
        let shaken = tungstenite::client::client_with_config(address, half, Some(config()));
        let (socket, _) = shaken.map_err(|error| match error {
            HandshakeError::Failure(error) => plain(error),
            HandshakeError::Interrupted(_) => ErrorKind::TimedOut.into(),
        })?;
        unless_gone(hangup.0.set_read_timeout(None))?;
        let writing = socket.get_ref().writing_twin();
        let writing = WebSocket::from_raw_socket(writing, Role::Client, Some(config()));
        Ok(Line {
            outgoing: Box::new(FramesOut {
                socket: writing,
                most: u64::MAX,
            }),
            incoming: Box::new(FramesIn(socket)),
            hangup: Box::new(hangup),
        })
    }
}

/// Редактор мог отказать и закрыть связь раньше, чем её настроили. Системы Apple настраивать закрытый с той стороны сокет
/// отказываются (`EINVAL`), а причина отказа в нём уже лежит, и прочитать её важнее.
fn unless_gone(set: io::Result<()>) -> io::Result<()> {
    match set {
        Err(error) if cfg!(target_vendor = "apple") && error.kind() == ErrorKind::InvalidInput => {
            Ok(())
        }
        set => set,
    }
}

fn config() -> WebSocketConfig {
    WebSocketConfig::default()
        // Кадр уходит одним обращением, сразу и целиком: на этом стоит [`Half`].
        .write_buffer_size(0)
        .max_message_size(Some(LARGEST_ANSWER_BYTES))
        .max_frame_size(Some(LARGEST_ANSWER_BYTES))
}

fn plain(error: Error) -> io::Error {
    match error {
        Error::Io(error) => error,
        other => io::Error::other(other),
    }
}

/// Половина сокета. Читает только одна из двух, а пишут обе: читающая сама отвечает на проверку связи. Библиотека отдаёт
/// кадр одним вызовом, и замок держат на весь вызов: кадры двух потоков не перемешиваются.
struct Half {
    from: Option<TcpStream>,
    to: Arc<Mutex<TcpStream>>,
}

impl Half {
    fn reading(socket: TcpStream) -> io::Result<Self> {
        Ok(Self {
            to: Arc::new(Mutex::new(socket.try_clone()?)),
            from: Some(socket),
        })
    }

    fn writing_twin(&self) -> Self {
        Self {
            from: None,
            to: Arc::clone(&self.to),
        }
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
        to.write_all(from)?;
        Ok(from.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct FramesOut {
    socket: WebSocket<Half>,
    most: u64,
}

impl Outgoing for FramesOut {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        let text = serde_json::to_string(message).map_err(|_| NotSent::Lost)?;
        within(text.len(), self.most)?;
        let sent = self.socket.send(Message::text(text));
        sent.map_err(|_| NotSent::Lost)
    }

    fn set_largest_message(&mut self, bytes: u64) {
        self.most = bytes;
    }
}

struct FramesIn(WebSocket<Half>);

impl Incoming for FramesIn {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        loop {
            match self.0.read() {
                Ok(Message::Text(text)) => {
                    return Ok(Some(serde_json::from_str(text.as_str())?));
                }
                // Проверка связи: ответ уходит при следующем чтении.
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => {}
                Ok(Message::Binary(_)) => return Err(ErrorKind::InvalidData.into()),
                Ok(Message::Close(_)) | Err(Error::ConnectionClosed | Error::AlreadyClosed) => {
                    // Прощание в ответ уходит при следующем обращении; не вышло — связи уже нет.
                    let _ = self.0.flush();
                    return Ok(None);
                }
                Err(error) => return Err(plain(error)),
            }
        }
    }
}

struct Socket(TcpStream);

impl Hangup for Socket {
    fn hang_up(&self) {
        // Отказ значит, что связи уже нет.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
