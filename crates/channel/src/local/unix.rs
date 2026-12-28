//! Сокет Unix в личной папке: чужому пользователю компьютера в неё нет входа.
use super::{LocalPlace, seating};
use crate::{
    book::Way,
    door::Shared,
    listener::{Listening, OpenError},
    turned::Why,
};
use std::{
    fs,
    io::ErrorKind,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{SocketAddr, UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub(super) const EXTENSION: &str = "sock";

/// Права на папку и на сам сокет: только владельцу.
const PRIVATE_FOLDER: u32 = 0o700;
const PRIVATE_SOCKET: u32 = 0o600;
/// Всё, что даёт права группе и остальным.
const OTHERS: u32 = 0o077;

/// Сколько байт занимает путь сокета (`sun_path` без последнего нуля). Сверяет его система, а число — для слов отказа.
#[cfg(any(target_os = "linux", target_os = "android"))]
const LONGEST_PATH: usize = 107;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const LONGEST_PATH: usize = 103;

/// Открытый локальный канал. Отпустили — сокета больше нет, а пришедшие через него отключены.
pub struct LocalDoor {
    /// Слушатель кончается раньше, чем рвут связи: иначе успел бы войти ещё один.
    listening: Option<Listening>,
    path: PathBuf,
    door: Arc<Shared>,
}

impl LocalDoor {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for LocalDoor {
    fn drop(&mut self) {
        self.listening = None;
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            eprintln!("Сокет {} не убран: {error}", self.path.display());
        }
        self.door.book().end_way(Way::Local);
    }
}

pub(crate) fn open(door: &Arc<Shared>, place: &LocalPlace) -> Result<LocalDoor, OpenError> {
    let path = place.folder.join(&place.name);
    check_length(&path)?;
    make_private(&place.folder)?;
    clear_leftover(&path)?;
    let listener = UnixListener::bind(&path)?;
    let door = Arc::clone(door);
    let mut opened = LocalDoor {
        listening: None,
        path: path.clone(),
        door: Arc::clone(&door),
    };
    fs::set_permissions(&path, fs::Permissions::from_mode(PRIVATE_SOCKET))?;
    let waking = listener.try_clone()?;
    let accept = move |is_over: &AtomicBool| {
        let (socket, _) = listener.accept()?;
        if !is_over.load(Ordering::Acquire) {
            welcome(&door, socket);
        }
        Ok(())
    };
    // Закрытый слушатель просыпается сам. Не вышло — стучатся к нему.
    let knock = move || {
        let shut = rustix::net::shutdown(&waking, rustix::net::Shutdown::Both);
        shut.is_ok() || UnixStream::connect(&path).is_ok()
    };
    opened.listening = Some(Listening::start(Way::Local, accept, knock)?);
    Ok(opened)
}

/// Имя сокета у системы короткое: сотня байт с небольшим, на macOS ещё меньше. Без этой проверки длинный путь кончился бы
/// загадочным «invalid argument». Сколько именно, решает сама система.
fn check_length(path: &Path) -> Result<(), OpenError> {
    let named = SocketAddr::from_pathname(path);
    named.map(drop).map_err(|_| OpenError::TooLong {
        path: path.to_owned(),
        bytes: path.as_os_str().len(),
        most: LONGEST_PATH,
    })
}

/// Заводит папку и проверяет, что чужим в неё хода нет. Чужих прав не меняет: папку мог выбрать человек.
fn make_private(folder: &Path) -> Result<(), OpenError> {
    let mut private = fs::DirBuilder::new();
    private.recursive(true).mode(PRIVATE_FOLDER);
    match private.create(folder) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => return Err(error.into()),
        _ => {}
    }
    let known = fs::symlink_metadata(folder)?;
    let is_own = known.uid() == rustix::process::geteuid().as_raw();
    if known.is_dir() && is_own && known.mode() & OTHERS == 0 {
        return Ok(());
    }
    Err(OpenError::NotPrivate(folder.to_owned()))
}

/// Сокет, оставшийся от упавшей программы, мешает открыть свой. Живой не трогают.
fn clear_leftover(path: &Path) -> Result<(), OpenError> {
    let known = match fs::symlink_metadata(path) {
        Ok(known) => known,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    if !(known.file_type().is_socket() && is_abandoned(path, REFUSAL_MAY_PASS_WITHIN)) {
        return Err(OpenError::Taken);
    }
    Ok(fs::remove_file(path)?)
}

/// Сколько не верить отказу. В Linux он окончателен: за сокетом никого нет, а при полной очереди подключение ждёт. macOS же и
/// полной очереди отвечает отказом (`sonewconn` в XNU), и живой сокет занятого редактора приняли бы за брошенный. Не настройка:
/// это свойство системы.
const REFUSAL_MAY_PASS_WITHIN: Duration = if cfg!(any(target_os = "linux", target_os = "android")) {
    Duration::ZERO
} else {
    Duration::from_millis(300)
};
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// Брошенный отказывает всё время, занятый — пока не разберёт очередь.
fn is_abandoned(path: &Path, patience: Duration) -> bool {
    let give_up = Instant::now() + patience;
    loop {
        let answer = UnixStream::connect(path);
        let is_refused = answer.is_err_and(|error| error.kind() == ErrorKind::ConnectionRefused);
        if !is_refused || Instant::now() >= give_up {
            return is_refused;
        }
        thread::sleep(TRIES_EVERY);
    }
}

fn welcome(door: &Arc<Shared>, socket: UnixStream) {
    if !is_same_user(&socket) {
        door.turn_away(Why::ForeignUser, Way::Local, None, None);
        return;
    }
    seating::seat(door, socket);
}

/// Папка чужих и так не пускает. Но права на неё человек мог и поменять, пока дверь открыта.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn is_same_user(socket: &UnixStream) -> bool {
    let peer = rustix::net::sockopt::socket_peercred(socket);
    peer.is_ok_and(|peer| peer.uid == rustix::process::geteuid())
}

/// Здесь система не говорит этого безопасным вызовом: держит одна папка.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn is_same_user(_: &UnixStream) -> bool {
    true
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Кто отказал и тут же ответил, жив: его сокет не убирают. Брошенный отказывает до конца срока.
    #[test]
    fn a_socket_that_answers_after_a_refusal_is_not_abandoned() {
        let folder = std::env::temp_dir().join(format!("fcd-busy-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let (path, fresh) = (folder.join("editor.sock"), folder.join("fresh.sock"));
        drop(UnixListener::bind(&path).unwrap());
        let brief = Duration::from_millis(30);
        assert!(is_abandoned(&path, brief));
        let listener = UnixListener::bind(&fresh).unwrap();
        let answering = thread::spawn({
            let path = path.clone();
            move || {
                thread::sleep(brief);
                // Одним движением: мига без файла не бывает.
                fs::rename(fresh, path).unwrap();
            }
        });
        assert!(!is_abandoned(&path, Duration::from_secs(10)));
        answering.join().unwrap();
        drop(listener);
        fs::remove_dir_all(&folder).unwrap();
    }
}
