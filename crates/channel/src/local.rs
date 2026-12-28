//! Локальный канал: сокет Unix в личной папке. Чужому пользователю компьютера в неё нет входа, а кто именно из своих программ
//! пришёл, решает секрет.
use crate::{
    book::{Call, Way},
    bytes,
    conversation::Conversation,
    door::{self, Shared},
    greeting::Trust,
    listener::{Listening, OpenError},
    turned::Why,
};
use kernel::reasons;
use protocol::{Refusal, RefusalCode, ServerMessage, lines::write_line};
use std::{
    fs,
    io::{self, ErrorKind},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{SocketAddr, UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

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

/// Где лежит сокет. Папка обязана принадлежать этому пользователю и быть закрытой для других; если её нет, она появится.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPlace {
    pub folder: PathBuf,
    pub name: String,
}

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
    let is_dead = known.file_type().is_socket()
        && UnixStream::connect(path)
            .is_err_and(|error| error.kind() == ErrorKind::ConnectionRefused);
    if !is_dead {
        return Err(OpenError::Taken);
    }
    Ok(fs::remove_file(path)?)
}

fn welcome(door: &Arc<Shared>, socket: UnixStream) {
    if !is_same_user(&socket) {
        door.turn_away(Why::ForeignUser, Way::Local, None, None);
        return;
    }
    if let Err(error) = seat(door, socket) {
        eprintln!("С локальной программой не вышло поговорить: {error}");
    }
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

fn seat(door: &Arc<Shared>, mut socket: UnixStream) -> io::Result<()> {
    let limits = door.limits();
    let call = Call::new(bytes::hangup_of(&socket)?);
    let Ok(seat) = door.seat(Way::Local, call) else {
        // В буфер нового сокета короткая строка помещается целиком: ждать собеседника не придётся.
        let refusal = Refusal::new(RefusalCode::Busy).because(reasons::DOOR_CROWDED);
        write_line(&mut socket, &ServerMessage::Refused { id: None, refusal })?;
        return socket.shutdown(Shutdown::Both);
    };
    let pipe = bytes::over_socket(socket, limits.stalled_after)?;
    let conversation = Conversation {
        door: Arc::clone(door),
        seat,
        way: Way::Local,
        trust: Trust::Secret { page: None },
        until: Instant::now() + limits.greet_within,
    };
    door::start(conversation, pipe)
}
