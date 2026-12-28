//! Разговор строками поверх потока байтов: локальный сокет, stdin и stdout.
use crate::{
    limits::STRANGER_BYTES,
    patience::{Patience, Socket, Source},
    pipe::{Arrived, Ended, Hangup, Incoming, Outgoing, Pipe, Stage, Waiting, read_message},
};
use protocol::{
    ServerMessage,
    lines::{LineError, LineReader, Reading, write_line},
};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::Shutdown,
    time::{Duration, Instant},
};

struct LinesIn<From> {
    reader: LineReader<From>,
    stage: Option<Stage>,
}

impl<From: Source> LinesIn<From> {
    fn new(from: From) -> Self {
        Self {
            reader: LineReader::new(from, STRANGER_BYTES),
            stage: None,
        }
    }

    fn patience(&self) -> Patience {
        match self.stage {
            Some(Stage::Greeting { until }) => Patience::Until(until),
            Some(Stage::Talking { stalled_after, .. }) if self.reader.is_mid_line() => {
                Patience::Each(stalled_after)
            }
            // Между сообщениями молчать можно сколько угодно: о конце чужой программы система скажет сразу.
            _ => Patience::Forever,
        }
    }
}

impl<From: Source> Incoming for LinesIn<From> {
    fn receive(&mut self) -> Result<Arrived, Ended> {
        loop {
            let patience = self.patience();
            self.reader.source_mut().wait(patience);
            match self.reader.read_on() {
                Ok(Reading::Line(line)) => return Ok(read_message(&line)),
                Ok(Reading::Unfinished) => {}
                Ok(Reading::End) => return Err(Ended::Finished),
                Err(LineError::TooLong { most }) => return Err(Ended::TooLarge { most }),
                Err(LineError::Io(error)) => return Err(ended(&error)),
            }
        }
    }

    fn enter(&mut self, stage: Stage, largest_message_bytes: usize) {
        self.stage = Some(stage);
        self.reader.set_most(largest_message_bytes);
    }

    fn wait_until_gone(&mut self) -> bool {
        self.reader.source_mut().wait_until_gone()
    }

    fn is_gone(&mut self) -> bool {
        self.reader.source_mut().is_gone()
    }

    fn discard(&mut self, at_most: Duration) {
        let source = self.reader.source_mut();
        source.wait(Patience::Until(Instant::now() + at_most));
        let mut nowhere = [0; 4096];
        while source.read(&mut nowhere).is_ok_and(|count| count > 0) {}
    }
}

pub(crate) fn ended(error: &io::Error) -> Ended {
    match error.kind() {
        ErrorKind::TimedOut => Ended::Late,
        _ => Ended::Lost,
    }
}

/// Куда уходят строки, и как сказать, что больше их не будет.
trait Sink: Write + Send {
    fn close(&mut self);
}

struct LinesOut<To>(To);

impl<To: Sink> Outgoing for LinesOut<To> {
    fn send(&mut self, message: ServerMessage) -> Result<(), Ended> {
        write_line(&mut self.0, &message).map_err(|_| Ended::Lost)
    }

    fn finish(&mut self) {
        self.0.close();
    }
}

struct SocketEnd<S>(S);

impl<S: Socket> Write for SocketEnd<S> {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        self.0.write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<S: Socket> Sink for SocketEnd<S> {
    fn close(&mut self) {
        // Отказ значит, что связи уже нет: говорить об этом некому.
        let _ = self.0.shut(Shutdown::Write);
    }
}

impl<S: Socket> Hangup for SocketEnd<S> {
    fn hang_up(&self) {
        let _ = self.0.shut(Shutdown::Both);
    }
}

/// Рвёт этот сокет.
pub(crate) fn hangup_of<S: Socket>(socket: &S) -> io::Result<Box<dyn Hangup>> {
    Ok(Box::new(SocketEnd(socket.twin()?)))
}

/// Нужен одному локальному каналу, а он есть не на всякой системе.
#[cfg(any(unix, windows))]
pub(crate) fn over_socket<S: Socket>(socket: S, stalled_after: Duration) -> io::Result<Pipe> {
    socket.set_writing_limit(Some(stalled_after))?;
    Ok(Pipe {
        outgoing: Box::new(LinesOut(SocketEnd(socket.twin()?))),
        incoming: Box::new(LinesIn::new(crate::patience::Patient::new(socket))),
        waiting: Waiting::Interruptible,
    })
}

/// Поток без сроков и без обрыва: stdin и stdout, труба к другой программе.
struct Plain<Stream>(Stream);

impl<From: Read> Read for Plain<From> {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        self.0.read(to)
    }
}

impl<From: Read + Send> Source for Plain<From> {
    fn wait(&mut self, _: Patience) {}
}

impl<To: Write> Write for Plain<To> {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        self.0.write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<To: Write + Send> Sink for Plain<To> {
    fn close(&mut self) {
        let _ = self.0.flush();
    }
}

/// Прервать чтение такого потока нечем.
pub(crate) struct Uninterruptible;

impl Hangup for Uninterruptible {
    fn hang_up(&self) {}
}

pub(crate) fn over_streams(
    from: impl Read + Send + 'static,
    to: impl Write + Send + 'static,
) -> Pipe {
    Pipe {
        incoming: Box::new(LinesIn::new(Plain(from))),
        outgoing: Box::new(LinesOut(Plain(to))),
        waiting: Waiting::UntilTheEnd,
    }
}
