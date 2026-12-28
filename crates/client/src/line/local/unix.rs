//! Сокет Unix, который редактор держит в личной папке.
use crate::line::{Hangup, Line, over_bytes};
use std::{
    io::{self, ErrorKind},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    thread,
    time::{Duration, Instant},
};

pub(super) const EXTENSION: &str = "sock";
pub(super) const WHAT: &str = "socket";
pub(super) const PERSONAL_FOLDERS: &[&str] = &["XDG_RUNTIME_DIR", "TMPDIR"];

/// Сколько не верить отказу. В Linux он окончателен: за сокетом никого нет, а при полной очереди подключение ждёт. macOS же и
/// полной очереди отвечает отказом (`sonewconn` в XNU), хотя редактор жив и разберёт её за миг. Не настройка: это свойство системы.
const REFUSAL_MAY_PASS_WITHIN: Duration = if cfg!(any(target_os = "linux", target_os = "android")) {
    Duration::ZERO
} else {
    Duration::from_millis(300)
};
const TRIES_EVERY: Duration = Duration::from_millis(5);

fn knock(path: &Path, patience: Duration) -> io::Result<UnixStream> {
    let give_up = Instant::now() + patience;
    loop {
        match UnixStream::connect(path) {
            Err(error)
                if error.kind() == ErrorKind::ConnectionRefused && Instant::now() < give_up =>
            {
                thread::sleep(TRIES_EVERY);
            }
            answer => return answer,
        }
    }
}

pub(super) fn is_live(path: &Path) -> bool {
    knock(path, REFUSAL_MAY_PASS_WITHIN).is_ok()
}

pub(super) fn dial(path: &Path) -> io::Result<Line> {
    let socket = knock(path, REFUSAL_MAY_PASS_WITHIN)?;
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::{fs, os::unix::net::UnixListener};

    /// Отказ, который проходит, терпеливый переждёт. Отказу мёртвого сокета верят, но не раньше срока.
    #[test]
    fn a_passing_refusal_is_waited_out_and_a_lasting_one_is_believed() {
        let folder = std::env::temp_dir().join(format!("fck-knock-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, fresh) = (folder.join("editor.sock"), folder.join("fresh.sock"));
        drop(UnixListener::bind(&path).unwrap());
        let brief = Duration::from_millis(30);
        let began = Instant::now();
        let refused = knock(&path, brief).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::ConnectionRefused);
        assert!(began.elapsed() >= brief);
        let listener = UnixListener::bind(&fresh).unwrap();
        let opening = thread::spawn({
            let path = path.clone();
            move || {
                thread::sleep(brief);
                // Одним движением: мига без файла не бывает.
                fs::rename(fresh, path).unwrap();
            }
        });
        knock(&path, Duration::from_secs(10)).unwrap();
        opening.join().unwrap();
        drop(listener);
        fs::remove_dir_all(&folder).unwrap();
    }
}
