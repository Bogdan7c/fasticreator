//! Отпечаток содержимого: одинаковые файлы в разных шаблонах узнают друг друга по нему.
use sha2::{Digest, Sha256};
use std::{
    fmt,
    io::{self, Read, Write},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Print([u8; 32]);

impl fmt::Display for Print {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .iter()
            .try_for_each(|byte| write!(formatter, "{byte:02x}"))
    }
}

impl Print {
    /// Первые восемь байт: короткий номер, когда совпадение двух разных файлов не страшно.
    pub fn short(self) -> u64 {
        let [a, b, c, d, e, f, g, h, ..] = self.0;
        u64::from_be_bytes([a, b, c, d, e, f, g, h])
    }
}

/// Отпечаток всего, что отдаст `content`.
pub fn print_of(mut content: impl Read) -> io::Result<Print> {
    let mut sink = Hashing::new(io::sink());
    io::copy(&mut content, &mut sink)?;
    Ok(sink.finish())
}

/// Запись, которая попутно считает отпечаток.
pub(crate) struct Hashing<W> {
    target: W,
    state: Sha256,
}

impl<W: Write> Hashing<W> {
    pub(crate) fn new(target: W) -> Self {
        Self {
            target,
            state: Sha256::new(),
        }
    }

    pub(crate) fn finish(self) -> Print {
        Print(self.state.finalize().into())
    }
}

impl<W: Write> Write for Hashing<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let written = self.target.write(bytes)?;
        self.state.update(&bytes[..written]);
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.target.flush()
    }
}
