//! Сокет Unix, который редактор держит в личной папке.
use crate::line::{Hangup, Line, over_bytes};
use std::{io, net::Shutdown, os::unix::net::UnixStream, path::Path};

pub(super) const EXTENSION: &str = "sock";
pub(super) const WHAT: &str = "socket";
pub(super) const PERSONAL_FOLDERS: &[&str] = &["XDG_RUNTIME_DIR", "TMPDIR"];

pub(super) fn is_live(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

pub(super) fn dial(path: &Path) -> io::Result<Line> {
    let socket = UnixStream::connect(path)?;
    let writing = socket.try_clone()?;
    let hangup = Socket(socket.try_clone()?);
    Ok(over_bytes(socket, writing, hangup))
}

struct Socket(UnixStream);

impl Hangup for Socket {
    fn hang_up(&self) {
        // Отказ значит, что связи уже нет.
        let _ = self.0.shutdown(Shutdown::Both);
    }
}
