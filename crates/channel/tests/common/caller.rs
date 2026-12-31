//! Чужая программа у локального канала: говорит с ним руками, байтами. Различается только способ подключиться, а сам разговор на
//! всех системах один.
use super::PATIENCE;
use channel::LocalDoor;
use std::{
    io::{self, Read, Write},
    path::Path,
    time::Duration,
};

#[cfg(unix)]
mod system {
    use std::{
        io::{self, ErrorKind},
        os::unix::net::{UnixListener, UnixStream},
        path::Path,
        thread,
        time::{Duration, Instant},
    };

    pub type Line = UnixStream;

    /// macOS отказывает и тогда, когда очередь входа полна: такой отказ пережидают.
    pub fn connect(path: &Path) -> io::Result<Line> {
        let give_up = Instant::now() + super::PATIENCE;
        loop {
            match UnixStream::connect(path) {
                Err(error)
                    if cfg!(target_vendor = "apple")
                        && error.kind() == ErrorKind::ConnectionRefused
                        && Instant::now() < give_up =>
                {
                    thread::sleep(Duration::from_millis(1));
                }
                answer => return answer,
            }
        }
    }

    pub fn wait_at_most(line: &Line, reading: Duration, writing: Duration) {
        for set in [
            line.set_read_timeout(Some(reading)),
            line.set_write_timeout(Some(writing)),
        ] {
            // Дверь уже отказала и закрылась: macOS срок такому сокету не назначает, а ответ в нём лежит.
            let is_gone = |error: &io::Error| {
                cfg!(target_vendor = "apple") && error.kind() == ErrorKind::InvalidInput
            };
            assert!(set.as_ref().err().is_none_or(is_gone), "{set:?}");
        }
    }

    pub fn die_at(path: &Path) {
        drop(UnixListener::bind(path).unwrap());
    }
}

#[cfg(windows)]
mod system {
    use std::{io, path::Path, time::Duration};

    pub type Line = pipes::PipeEnd;

    pub fn connect(path: &Path) -> io::Result<Line> {
        pipes::connect(path)
    }

    pub fn wait_at_most(line: &Line, reading: Duration, writing: Duration) {
        line.set_read_timeout(Some(reading));
        line.set_write_timeout(Some(writing));
    }

    pub fn die_at(path: &Path) {
        let name = r"\\.\pipe\fasticreator-0123456789abcdef0123456789abcdef";
        std::fs::write(path, format!("{name}\n")).unwrap();
    }
}

pub struct Caller(system::Line);

impl Caller {
    pub fn at(path: &Path) -> io::Result<Self> {
        let caller = Self(system::connect(path)?);
        caller.wait_at_most(PATIENCE, PATIENCE);
        Ok(caller)
    }

    pub fn come(local: &LocalDoor) -> Self {
        Self::at(local.path()).unwrap()
    }

    pub fn wait_at_most(&self, reading: Duration, writing: Duration) {
        system::wait_at_most(&self.0, reading, writing);
    }

    /// Закрывает свою половину: сказано всё, а ответов ещё ждут. У именованного канала Windows половин нет.
    #[cfg(unix)]
    pub fn finish_speaking(&self) {
        self.0.shutdown(std::net::Shutdown::Write).unwrap();
    }
}

impl Read for Caller {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        self.0.read(to)
    }
}

impl Write for Caller {
    fn write(&mut self, from: &[u8]) -> io::Result<usize> {
        self.0.write(from)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

/// Оставляет по этому пути то, что оставил бы упавший редактор.
pub fn leave_dead(path: &Path) {
    system::die_at(path);
    assert!(path.exists(), "файл остался");
}
