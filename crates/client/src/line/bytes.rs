//! Сообщения строками поверх потока байтов.
use super::{Hangup, Incoming, LARGEST_ANSWER_BYTES, Line, NotSent, Outgoing};
use protocol::{
    ClientMessage, ServerMessage,
    lines::{LineError, LineReader, Reading},
};
use std::io::{self, ErrorKind, Read, Write};

/// Связь поверх любой пары потоков.
pub fn over_bytes(
    from: impl Read + Send + 'static,
    to: impl Write + Send + 'static,
    hangup: impl Hangup + 'static,
) -> Line {
    Line {
        outgoing: Box::new(LinesOut { to, most: u64::MAX }),
        incoming: Box::new(LinesIn(LineReader::new(from, LARGEST_ANSWER_BYTES))),
        hangup: Box::new(hangup),
    }
}

struct LinesOut<To> {
    to: To,
    most: u64,
}

impl<To: Write + Send> Outgoing for LinesOut<To> {
    fn send(&mut self, message: &ClientMessage) -> Result<(), NotSent> {
        let mut line = serde_json::to_vec(message).map_err(|_| NotSent::Lost)?;
        within(line.len(), self.most)?;
        line.push(b'\n');
        let sent = self.to.write_all(&line).and_then(|()| self.to.flush());
        sent.map_err(|_| NotSent::Lost)
    }

    fn set_largest_message(&mut self, bytes: u64) {
        self.most = bytes;
    }
}

/// Помещается ли сообщение в предел ядра.
pub(super) fn within(length: usize, most: u64) -> Result<(), NotSent> {
    let bytes = u64::try_from(length).unwrap_or(u64::MAX);
    if bytes > most {
        return Err(NotSent::TooLarge { bytes, most });
    }
    Ok(())
}

struct LinesIn<From>(LineReader<From>);

impl<From: Read + Send> Incoming for LinesIn<From> {
    fn receive(&mut self) -> io::Result<Option<ServerMessage>> {
        loop {
            match self.0.read_on() {
                Ok(Reading::Line(line)) => return Ok(Some(serde_json::from_slice(&line)?)),
                Ok(Reading::Unfinished) => {}
                Ok(Reading::End) => return Ok(None),
                Err(LineError::Io(error)) => return Err(error),
                Err(LineError::TooLong { .. }) => return Err(ErrorKind::OutOfMemory.into()),
            }
        }
    }
}
