//! Канал обещает то же, что сокет: сроки, обрыв из другого потока, посланное не теряется. И то, что нужно только здесь: файл с
//! именем нельзя ни подменить, ни выдать за живой.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use pipes::{Listener, OpenError, PipeEnd, Sign, connect, is_held, open};
use std::{
    fs,
    io::{ErrorKind, Read, Write},
    path::PathBuf,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

/// Дольше этого ничего здесь не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);
/// Столько ждут того, чего быть не должно. Часы Windows идут шагами по 16 мс, и короче мерить нечего.
const A_WHILE: Duration = Duration::from_millis(200);

/// Своя папка проверки внутри личной; кончится вместе с ней.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fcp-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self(folder)
    }

    fn sign(&self) -> PathBuf {
        self.0.join("editor.pipe")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Открытый канал. Закрывают его, как велено: сначала файл, потом сам канал.
struct Editor {
    _sign: Sign,
    listener: Arc<Listener>,
}

impl Editor {
    fn at(folder: &Folder) -> Self {
        let (listener, sign) = open(&folder.sign()).unwrap();
        Self {
            _sign: sign,
            listener: Arc::new(listener),
        }
    }

    /// Обе стороны одного разговора: редактора и клиента.
    fn talk(&self, folder: &Folder) -> (PipeEnd, PipeEnd) {
        let listener = Arc::clone(&self.listener);
        let accepting = thread::spawn(move || listener.accept().unwrap().unwrap());
        let client = connect(&folder.sign()).unwrap();
        let editor = accepting.join().unwrap();
        for end in [&editor, &client] {
            end.set_read_timeout(Some(PATIENCE));
            end.set_write_timeout(Some(PATIENCE));
        }
        (editor, client)
    }
}

fn read_all(end: &mut PipeEnd) -> Vec<u8> {
    let mut read = Vec::new();
    end.read_to_end(&mut read).unwrap();
    read
}

#[test]
fn both_sides_speak_at_once_and_nothing_is_lost() {
    let folder = Folder::new("both");
    let editor = Editor::at(&folder);
    let (mut own, mut guest) = editor.talk(&folder);
    // Намного больше того, что канал держит у себя.
    let long: Vec<u8> = (0..3_000_000_u32).map(|number| number as u8).collect();
    let speaking = |mut end: PipeEnd, long: Vec<u8>| {
        thread::spawn(move || {
            for piece in long.chunks(777_777) {
                end.write_all(piece).unwrap();
            }
        })
    };
    let speakers = [
        speaking(own.clone(), long.clone()),
        speaking(guest.clone(), long.clone()),
    ];
    let mut heard = vec![0; long.len()];
    for end in [&mut own, &mut guest] {
        end.read_exact(&mut heard).unwrap();
        assert!(heard == long);
    }
    for speaker in speakers {
        speaker.join().unwrap();
    }
}

/// Сказал и сразу ушёл: посланное дочитают, а за ним придёт конец. Так бывает с обеих сторон.
#[test]
fn what_was_said_before_leaving_is_heard() {
    let folder = Folder::new("said");
    let editor = Editor::at(&folder);
    for number in 0..100 {
        let words = format!("words {number}\n");
        let (mut own, mut guest) = editor.talk(&folder);
        own.write_all(words.as_bytes()).unwrap();
        own.cut();
        drop(own);
        assert_eq!(read_all(&mut guest), words.as_bytes());

        let (mut own, mut guest) = editor.talk(&folder);
        guest.write_all(words.as_bytes()).unwrap();
        drop(guest);
        assert_eq!(read_all(&mut own), words.as_bytes());
        assert!(own.is_left());
    }
}

#[test]
fn a_silent_side_runs_out_of_time() {
    let folder = Folder::new("silent");
    let editor = Editor::at(&folder);
    let (mut own, mut guest) = editor.talk(&folder);
    own.set_read_timeout(Some(A_WHILE));
    let begun = Instant::now();
    let late = own.read(&mut [0; 16]).unwrap_err();
    assert_eq!(late.kind(), ErrorKind::TimedOut);
    assert!(begun.elapsed() >= A_WHILE / 2);
    // Разговор при этом цел.
    guest.write_all(b"here").unwrap();
    own.set_read_timeout(None);
    let mut heard = [0; 4];
    own.read_exact(&mut heard).unwrap();
    assert_eq!(&heard, b"here");
}

/// Собеседник не читает. Запись встаёт, срок выходит, и глухой никого не держит.
#[test]
fn a_deaf_side_runs_out_of_time_too() {
    let folder = Folder::new("deaf");
    let editor = Editor::at(&folder);
    let (mut own, guest) = editor.talk(&folder);
    own.set_write_timeout(Some(A_WHILE));
    let piece = vec![7; 256 * 1024];
    let refused = (0..10).find_map(|_| own.write_all(&piece).err());
    assert_eq!(refused.unwrap().kind(), ErrorKind::TimedOut);
    let begun = Instant::now();
    own.cut();
    drop(own);
    assert!(begun.elapsed() < Duration::from_secs(10));
    drop(guest);
}

#[test]
fn a_cut_ends_both_waiting_and_writing() {
    let folder = Folder::new("cut");
    let editor = Editor::at(&folder);
    let (own, mut guest) = editor.talk(&folder);
    own.set_read_timeout(None);
    let mut reading = own.clone();
    let waiting = thread::spawn(move || reading.read(&mut [0; 16]).unwrap());
    thread::sleep(A_WHILE);
    own.cut();
    assert_eq!(waiting.join().unwrap(), 0);
    let mut writing = own.clone();
    let refused = writing.write(b"more").unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::BrokenPipe);
    assert!(own.is_left());
    drop((own, writing));
    assert!(read_all(&mut guest).is_empty());
}

/// Собеседник прислал и ушёл, а присланного ещё не читали: об уходе уже известно, а присланное цело.
#[test]
fn leaving_is_noticed_before_everything_is_read() {
    let folder = Folder::new("left");
    let editor = Editor::at(&folder);
    let (mut own, mut guest) = editor.talk(&folder);
    let said = vec![5; 20_000];
    guest.write_all(&said).unwrap();
    assert!(!own.is_left(), "ещё здесь");
    drop(guest);
    let until = Instant::now() + PATIENCE;
    while !own.is_left() {
        assert!(Instant::now() < until, "ухода не заметили");
        thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(read_all(&mut own), said);
}

#[test]
fn a_stopped_listener_lets_its_thread_go() {
    let folder = Folder::new("stop");
    let editor = Editor::at(&folder);
    let listener = Arc::clone(&editor.listener);
    let accepting = thread::spawn(move || listener.accept().unwrap().is_none());
    thread::sleep(A_WHILE);
    editor.listener.stop();
    assert!(accepting.join().unwrap());
    assert!(editor.listener.accept().unwrap().is_none());
}

/// Живой редактор держит свой файл: второй туда не сядет, и убрать файл или переписать его нельзя. Имя каждый раз новое.
#[test]
fn a_live_sign_is_not_taken_and_a_dead_one_is() {
    let folder = Folder::new("sign");
    let path = folder.sign();
    let first = Editor::at(&folder);
    let name = fs::read_to_string(&path).unwrap();
    assert!(name.starts_with(r"\\.\pipe\fasticreator-"), "{name}");
    assert!(is_held(&path));
    assert!(matches!(open(&path), Err(OpenError::Taken)));
    assert!(fs::remove_file(&path).is_err());
    assert!(fs::write(&path, "other").is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), name);
    drop(first);
    assert!(!path.exists(), "за собой убрали");

    // Упавший редактор файла не убрал.
    fs::write(&path, &name).unwrap();
    assert!(!is_held(&path));
    let second = Editor::at(&folder);
    assert!(is_held(&path));
    assert_ne!(fs::read_to_string(&path).unwrap(), name);
    drop(second);

    for foreign in ["notes", ""] {
        fs::write(&path, foreign).unwrap();
        assert!(matches!(open(&path), Err(OpenError::Taken)), "{foreign:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), foreign);
    }
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(matches!(open(&path), Err(OpenError::Taken)));
}

/// Редактор упал, а его имя канала занял другой. Канал отвечает, но файла никто не держит: секрета ему не скажут.
#[test]
fn a_channel_nobody_vouches_for_is_not_trusted() {
    let folder = Folder::new("impostor");
    let impostor = Editor::at(&folder);
    let left = folder.0.join("left.pipe");
    fs::write(&left, fs::read(folder.sign()).unwrap()).unwrap();
    let refused = connect(&left).err().unwrap();
    assert_eq!(refused.kind(), ErrorKind::ConnectionRefused, "{refused}");
    drop(impostor);
    let nobody = connect(&left).err().unwrap();
    assert_eq!(nobody.kind(), ErrorKind::NotFound, "{nobody}");
    fs::write(&left, "notes").unwrap();
    let foreign = connect(&left).err().unwrap();
    assert_eq!(foreign.kind(), ErrorKind::InvalidData, "{foreign}");
}

/// Папке снаружи личной не верят ни редактор, ни клиент, и ничего в ней не заводят. Ссылка наружу — тоже снаружи.
#[test]
fn a_place_outside_the_personal_folder_is_refused() {
    let outside = PathBuf::from(std::env::var_os("PUBLIC").unwrap())
        .join(format!("fcp-outside-{}", std::process::id()));
    let refused = open(&outside.join("editor.pipe")).err().unwrap();
    assert!(matches!(refused, OpenError::NotPrivate(named) if named == outside));
    assert!(!outside.exists());

    fs::create_dir(&outside).unwrap();
    let planted = outside.join("editor.pipe");
    fs::write(
        &planted,
        r"\\.\pipe\fasticreator-0123456789abcdef0123456789abcdef",
    )
    .unwrap();
    let refused = connect(&planted).err().unwrap();
    assert_eq!(refused.kind(), ErrorKind::PermissionDenied);

    let folder = Folder::new("link");
    // Ссылку Windows разрешает завести не всем: где нельзя, проверять здесь нечего.
    let is_linked = std::os::windows::fs::symlink_dir(&outside, &folder.0).is_ok();
    if is_linked {
        let refused = open(&folder.sign()).err().unwrap();
        assert!(matches!(refused, OpenError::NotPrivate(_)));
        fs::remove_dir(&folder.0).unwrap();
    }
    fs::remove_dir_all(&outside).unwrap();
}

/// Путь длиннее 260 знаков: имя канала от него не зависит, а файл открывают и по такому.
#[test]
fn a_long_path_is_as_good_as_a_short_one() {
    let folder = Folder::new("long");
    let deep = folder.0.join("n".repeat(120)).join("n".repeat(120));
    let path = deep.join("editor.pipe");
    assert!(path.as_os_str().len() > 260);
    let (listener, _sign) = open(&path).unwrap();
    let accepting = thread::spawn(move || listener.accept().unwrap().is_some());
    let _guest = connect(&path).unwrap();
    assert!(accepting.join().unwrap());
}

/// Чужая программа без нашей библиотеки: прочла имя из файла и открыла канал как обычный файл.
#[test]
fn a_program_opens_the_channel_like_a_file() {
    let folder = Folder::new("file");
    let editor = Editor::at(&folder);
    let listener = Arc::clone(&editor.listener);
    let answering = thread::spawn(move || {
        let mut own = listener.accept().unwrap().unwrap();
        own.set_read_timeout(Some(PATIENCE));
        let mut asked = [0; 4];
        own.read_exact(&mut asked).unwrap();
        own.write_all(&asked).unwrap();
        // Ждёт, пока гость уйдёт сам.
        own.read(&mut asked).unwrap()
    });
    let name = fs::read_to_string(folder.sign()).unwrap();
    let mut guest = fs::File::options()
        .read(true)
        .write(true)
        .open(name.trim())
        .unwrap();
    // У файла сроков нет, поэтому за временем смотрят отсюда.
    let (told, heard) = mpsc::channel();
    thread::spawn(move || {
        guest.write_all(b"ping").unwrap();
        let mut answer = [0; 4];
        guest.read_exact(&mut answer).unwrap();
        told.send(answer).unwrap();
    });
    assert_eq!(&heard.recv_timeout(PATIENCE).unwrap(), b"ping");
    assert_eq!(answering.join().unwrap(), 0);
}

/// Пришедшие и тут же ушедшие никому не мешают: ни редактору принимать дальше, ни тому, кто пришёл всерьёз.
#[test]
fn those_who_left_at_once_do_not_close_the_way() {
    let folder = Folder::new("gone");
    let editor = Editor::at(&folder);
    let name = fs::read_to_string(folder.sign()).unwrap();
    let listener = Arc::clone(&editor.listener);
    let accepting = thread::spawn(move || {
        while let Some(mut end) = listener.accept().unwrap() {
            end.set_read_timeout(Some(PATIENCE));
            let mut said = [0; 4];
            if end.read_exact(&mut said).is_ok() {
                return said;
            }
        }
        panic!("канал остановили раньше времени");
    });
    for _ in 0..300 {
        // Свободного места может и не быть: редактор как раз готовит следующее.
        let _ = fs::File::options().read(true).write(true).open(name.trim());
    }
    let mut guest = connect(&folder.sign()).unwrap();
    guest.write_all(b"here").unwrap();
    assert_eq!(&accepting.join().unwrap(), b"here");
}

/// Чужая программа зовёт нас из своей задачи tokio. Терпение той к долгой работе кончается после сотни-другой обращений, и
/// уснуть на этом навсегда нельзя.
#[test]
fn a_task_of_another_runtime_may_talk_too() {
    let folder = Folder::new("task");
    let editor = Editor::at(&folder);
    let (mut own, mut guest) = editor.talk(&folder);
    let answering = thread::spawn(move || {
        let mut said = [0; 1];
        while own.read(&mut said).unwrap() > 0 {
            own.write_all(&said).unwrap();
        }
    });
    let (told, heard) = mpsc::channel();
    thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let task = async move {
            for number in 0..1000_u32 {
                let said = [number as u8];
                guest.write_all(&said).unwrap();
                let mut answer = [0; 1];
                guest.read_exact(&mut answer).unwrap();
                assert_eq!(said, answer);
            }
        };
        runtime.block_on(async { runtime.spawn(task).await.unwrap() });
        told.send(()).unwrap();
    });
    heard.recv_timeout(PATIENCE).unwrap();
    answering.join().unwrap();
}

/// Толпа приходит разом: место находится каждому.
#[test]
fn a_crowd_gets_in_one_after_another() {
    let folder = Folder::new("crowd");
    let editor = Editor::at(&folder);
    let path = folder.sign();
    let listener = Arc::clone(&editor.listener);
    let accepting = thread::spawn(move || {
        let ends: Vec<_> = (0..100).map(|_| listener.accept().unwrap()).collect();
        ends.iter().filter(|end| end.is_some()).count()
    });
    let guests: Vec<_> = (0..100)
        .map(|_| {
            let path = path.clone();
            thread::spawn(move || connect(&path).unwrap())
        })
        .collect();
    let inside: Vec<_> = guests.into_iter().map(|one| one.join().unwrap()).collect();
    assert_eq!((accepting.join().unwrap(), inside.len()), (100, 100));
}
