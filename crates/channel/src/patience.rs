//! Сколько ждать собеседника. Сокету срок говорят перед каждым чтением: на приветствие он один на всё, а в разговоре — на каждый
//! кусок.
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{Shutdown, TcpStream},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Patience {
    /// Всё, что надо, обязано прийти к этому мигу, на сколько бы кусков оно ни разбилось.
    Until(Instant),
    /// Столько ждут каждого куска.
    Each(Duration),
    Forever,
}

/// Откуда приходят байты.
pub(crate) trait Source: Read + Send {
    /// Канал без сроков вправе этого не уметь: stdin ждут, сколько он молчит.
    fn wait(&mut self, patience: Patience);
}

/// Сокет: и локальный, и сетевой.
pub(crate) trait Socket: Read + Write + Send + Sync + Sized + 'static {
    /// Второй конец того же сокета: один поток читает, другой пишет.
    fn twin(&self) -> io::Result<Self>;
    fn set_reading_limit(&self, limit: Option<Duration>) -> io::Result<()>;
    fn set_writing_limit(&self, limit: Option<Duration>) -> io::Result<()>;
    fn shut(&self, how: Shutdown) -> io::Result<()>;
}

macro_rules! sockets {
    ($($(#[$when:meta])* $name:ty),+ $(,)?) => {$(
        $(#[$when])*
        impl Socket for $name {
            fn twin(&self) -> io::Result<Self> {
                self.try_clone()
            }

            fn set_reading_limit(&self, limit: Option<Duration>) -> io::Result<()> {
                self.set_read_timeout(limit)
            }

            fn set_writing_limit(&self, limit: Option<Duration>) -> io::Result<()> {
                self.set_write_timeout(limit)
            }

            fn shut(&self, how: Shutdown) -> io::Result<()> {
                self.shutdown(how)
            }
        }
    )+};
}

sockets! {
    TcpStream,
    #[cfg(unix)]
    std::os::unix::net::UnixStream,
}

/// Читает сокет не дольше, чем велено. Вышедший срок — всегда [`ErrorKind::TimedOut`], как бы его ни называла система.
#[derive(Debug)]
pub(crate) struct Patient<S> {
    socket: S,
    patience: Patience,
    /// Срок, о котором система уже знает: повторять его незачем.
    told: Option<Duration>,
}

impl<S: Socket> Patient<S> {
    /// У нового сокета срока нет.
    pub fn new(socket: S) -> Self {
        Self {
            socket,
            patience: Patience::Forever,
            told: None,
        }
    }

    fn limit(&self) -> io::Result<Option<Duration>> {
        match self.patience {
            Patience::Until(end) => {
                let left = end.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(ErrorKind::TimedOut.into());
                }
                Ok(Some(left))
            }
            Patience::Each(limit) => Ok(Some(limit)),
            Patience::Forever => Ok(None),
        }
    }
}

impl<S: Socket> Source for Patient<S> {
    fn wait(&mut self, patience: Patience) {
        self.patience = patience;
    }
}

impl<S: Socket> Read for Patient<S> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let limit = self.limit()?;
        if limit != self.told {
            self.socket.set_reading_limit(limit)?;
            self.told = limit;
        }
        self.socket.read(to).map_err(in_one_word)
    }
}

/// Unix называет вышедший срок `WouldBlock`, Windows — `TimedOut`.
pub(crate) fn in_one_word(error: io::Error) -> io::Error {
    match error.kind() {
        ErrorKind::WouldBlock => ErrorKind::TimedOut.into(),
        _ => error,
    }
}
