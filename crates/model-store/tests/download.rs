//! Скачивание целиком: настоящий HTTP на своём сервере, настоящие файлы на диске.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use model_store::{Download, Fetched, Model, Presence, RemoteFile, Store, StoreError, Terms};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(20);
const SIZE: usize = 3_000_000;

/// Как сервер отвечает на очередной запрос.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Manner {
    Honest,
    /// Обрывает связь, отдав столько байт.
    Drops(usize),
    /// Не умеет продолжать с середины.
    ForgetsRange,
    Status(&'static str),
    /// Отдаёт понемногу, чтобы успеть отменить.
    Slow,
    /// Отвечает не сразу.
    Thinks,
    /// Отвечает не сразу, а продолжать с середины не умеет.
    ThinksAndForgets,
}

/// Сервер, который помнит, с какого места у него просили.
struct Server {
    address: String,
    asked: Arc<Mutex<Vec<usize>>>,
}

impl Server {
    /// Ответы идут по порядку; последний повторяется.
    fn new(content: Vec<u8>, manners: Vec<Manner>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (log, content) = (asked.clone(), Arc::new(content));
        thread::spawn(move || {
            let turn = AtomicUsize::new(0);
            for stream in listener.incoming() {
                let turn = turn.fetch_add(1, Ordering::Relaxed);
                let manner = manners[turn.min(manners.len() - 1)];
                let (log, content) = (log.clone(), content.clone());
                // Клиент вправе оборвать разговор на полуслове.
                thread::spawn(move || drop(answer(&stream.unwrap(), manner, &content, &log)));
            }
        });
        Self { address, asked }
    }

    fn asked(&self) -> Vec<usize> {
        self.asked.lock().unwrap().clone()
    }
}

fn answer(
    mut stream: &TcpStream,
    manner: Manner,
    content: &[u8],
    log: &Mutex<Vec<usize>>,
) -> std::io::Result<()> {
    let mut from = 0;
    for line in BufReader::new(stream).lines() {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(range) = line.strip_prefix("range: bytes=") {
            from = range.trim_end_matches('-').parse().unwrap();
        }
    }
    log.lock().unwrap().push(from);
    let status = match manner {
        Manner::Status(status) => status,
        _ if from > 0 && !matches!(manner, Manner::ForgetsRange | Manner::ThinksAndForgets) => {
            "206 Partial Content"
        }
        _ => {
            from = 0;
            "200 OK"
        }
    };
    if matches!(manner, Manner::Thinks | Manner::ThinksAndForgets) {
        thread::sleep(Duration::from_millis(500));
    }
    let body = &content[from..];
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    match manner {
        Manner::Status(_) => Ok(()),
        Manner::Drops(count) => stream.write_all(&body[..count.min(length)]),
        Manner::Slow => body.chunks(50_000).try_for_each(|chunk| {
            thread::sleep(Duration::from_millis(20));
            stream.write_all(chunk)
        }),
        Manner::Honest | Manner::ForgetsRange | Manner::Thinks | Manner::ThinksAndForgets => {
            stream.write_all(body)
        }
    }
}

/// Папка теста, исчезает вместе с ним.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("model-store-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn content() -> Vec<u8> {
    (0..SIZE).map(|index| (index * 7 % 251) as u8).collect()
}

fn model(server: &Server) -> Model {
    let content = content();
    let sum = Sha256::digest(&content);
    Model {
        id: "tiny".into(),
        name: "Tiny".into(),
        about: "For tests".into(),
        license: "MIT".into(),
        terms: Terms::AnyUse,
        files: vec![RemoteFile {
            name: "weights".into(),
            url: format!("{}/weights", server.address),
            bytes: SIZE as u64,
            sha256: sum.iter().map(|byte| format!("{byte:02x}")).collect(),
        }],
    }
}

/// Скачанное сразу встаёт на место.
fn wait(download: &Download) -> Result<PathBuf, StoreError> {
    fetched(download)?.publish()
}

fn fetched(download: &Download) -> Result<Fetched, StoreError> {
    let start = Instant::now();
    loop {
        if let Some(outcome) = download.poll() {
            return outcome;
        }
        assert!(
            start.elapsed() < WAIT,
            "скачивание зависло: {:?}",
            download.progress()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// Ждёт, пока придёт хотя бы столько байт. Отказ виден сразу, а не бесконечным ожиданием.
fn wait_for_bytes(download: &Download, count: u64) {
    let start = Instant::now();
    while download.progress().0 < count {
        if let Some(outcome) = download.poll() {
            panic!("скачивание кончилось раньше времени: {outcome:?}");
        }
        assert!(start.elapsed() < WAIT, "скачивание не идёт");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_broken_connection_continues_from_the_same_place() {
    let folder = Folder::new("broken");
    let store = Store::new(folder.0.clone());
    let server = Server::new(
        content(),
        vec![
            Manner::Drops(1_000_000),
            Manner::Status("503 Busy"),
            Manner::Honest,
        ],
    );
    let model = model(&server);
    assert_eq!(store.presence(&model), Presence::Absent);
    let changes = Arc::new(AtomicUsize::new(0));
    let counter = changes.clone();
    let download = store
        .download(&model, move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })
        .unwrap();
    let path = wait(&download).unwrap();
    assert_eq!(fs::read(path.join("weights")).unwrap(), content());
    assert_eq!(store.presence(&model), Presence::Ready);
    assert_eq!(download.progress(), (SIZE as u64, SIZE as u64));
    assert!(changes.load(Ordering::Relaxed) > 0);
    let asked = server.asked();
    assert_eq!((asked.len(), asked[0]), (3, 0));
    assert!(asked[1] > 0 && asked[1] == asked[2], "{asked:?}");
    assert!(!path.join("weights.part").exists());
    // Готовую модель второй раз не качают.
    wait(&store.download(&model, || {}).unwrap()).unwrap();
    assert_eq!(server.asked().len(), 3);
}

#[test]
fn a_cancelled_download_is_continued_later() {
    let folder = Folder::new("cancelled");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Slow, Manner::Honest]);
    let model = model(&server);
    let download = store.download(&model, || {}).unwrap();
    wait_for_bytes(&download, 200_000);
    // Второе окно в это время не мешает первому.
    let second = store.download(&model, || {}).unwrap();
    drop(download);
    let path = wait(&second).unwrap();
    assert_eq!(fs::read(path.join("weights")).unwrap(), content());
    let asked = server.asked();
    assert!(asked[1] >= 200_000, "{asked:?}");
}

/// Скачанное наполовину лежит на диске. Сервер думает, а человек тем временем передумал; ответ приходит, и начинать в нём предлагают сначала. Недокачанное цело: в
/// следующий раз его продолжат.
#[test]
fn a_late_answer_does_not_spoil_what_is_already_here() {
    let folder = Folder::new("late");
    let store = Store::new(folder.0.clone());
    let manners = vec![Manner::Slow, Manner::ThinksAndForgets, Manner::Honest];
    let server = Server::new(content(), manners);
    let model = model(&server);
    let download = store.download(&model, || {}).unwrap();
    wait_for_bytes(&download, 200_000);
    drop(download);
    let second = store.download(&model, || {}).unwrap();
    let deadline = Instant::now() + WAIT;
    while !second.awaits_network() || server.asked().len() < 2 {
        assert!(Instant::now() < deadline, "до сервера не дошло");
        thread::sleep(Duration::from_millis(1));
    }
    // Ещё думает.
    drop(second);
    let path = wait(&store.download(&model, || {}).unwrap()).unwrap();
    assert_eq!(fs::read(path.join("weights")).unwrap(), content());
    let asked = server.asked();
    assert!(asked[2] >= 200_000, "скачанное пропало: {asked:?}");
}

/// Скачанное и сверенное ещё не модель: имя ей даёт тот, кто заказывал. Не дал — всё остаётся на диске, и второй раз из сети не берут ничего. Пока он
/// решает, в папку никто не пишет.
#[test]
fn a_model_gets_its_name_from_the_one_who_ordered_it() {
    let folder = Folder::new("unnamed");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Honest]);
    let model = model(&server);
    let bytes = SIZE as u64;
    let unnamed = fetched(&store.download(&model, || {}).unwrap()).unwrap();
    assert_eq!(store.presence(&model), Presence::Partial { bytes });
    let second = wait(&store.download(&model, || {}).unwrap());
    assert!(matches!(second, Err(StoreError::Busy)), "{second:?}");
    drop(unnamed);
    assert_eq!(store.presence(&model), Presence::Partial { bytes });
    let place = wait(&store.download(&model, || {}).unwrap()).unwrap();
    assert_eq!(fs::read(place.join("weights")).unwrap(), content());
    assert_eq!(store.presence(&model), Presence::Ready);
    assert_eq!(server.asked().len(), 1);
}

/// Сервер отказывает раз за разом, и ни байта нет. Скачивание всё равно подаёт голос при каждой попытке: молчащего сочли бы зависшим.
#[test]
fn every_attempt_is_heard_even_without_a_byte() {
    let busy = Manner::Status("503 Busy");
    let server = Server::new(content(), vec![busy, busy, Manner::Honest]);
    let model = model(&server);
    let folder = Folder::new("attempts");
    let store = Store::new(folder.0.clone());
    let asked = Arc::clone(&server.asked);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let download = store.download(&model, {
        let heard = Arc::clone(&heard);
        move || heard.lock().unwrap().push(asked.lock().unwrap().len())
    });
    assert!(wait(&download.unwrap()).is_ok());
    let heard = heard.lock().unwrap();
    for attempt in 0..3 {
        assert!(
            heard.contains(&attempt),
            "молчала попытка {attempt}: {heard:?}"
        );
    }
}

/// Сервер думает, и ни байта нет. О том, что ждут сети, скачивание говорит само: зависшим его не сочтут, сколько бы терпения ни осталось. Кончило — уже не
/// ждёт.
#[test]
fn a_download_says_that_it_waits_for_the_network() {
    let server = Server::new(content(), vec![Manner::Thinks]);
    let model = model(&server);
    let folder = Folder::new("thinks");
    let store = Store::new(folder.0.clone());
    let download = store.download(&model, || ()).unwrap();
    let deadline = Instant::now() + WAIT;
    while !download.awaits_network() {
        assert!(Instant::now() < deadline, "не сказало");
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(download.progress().0, 0);
    let fetched = fetched(&download).unwrap();
    assert!(!download.awaits_network());
    fetched.publish().unwrap();
}

/// Поток скачивания упал посреди дела. Тот, кто ждёт, узнаёт об этом, а скачанное остаётся на диске.
#[test]
fn a_crashed_download_answers_too() {
    let server = Server::new(content(), vec![Manner::Slow, Manner::Honest]);
    let model = model(&server);
    let folder = Folder::new("crashed");
    let store = Store::new(folder.0.clone());
    // Первый раз зовут ещё до первого байта, второй — когда на диске уже что-то есть.
    let calls = AtomicUsize::new(0);
    let download = store.download(&model, move || {
        let is_second = calls.fetch_add(1, Ordering::SeqCst) == 1;
        assert!(!is_second, "так падает поток");
    });
    let outcome = wait(&download.unwrap());
    assert!(matches!(outcome, Err(StoreError::Crashed)), "{outcome:?}");
    assert!(matches!(store.presence(&model), Presence::Partial { .. }));
    let again = store.download(&model, || ()).unwrap();
    assert!(wait(&again).is_ok(), "место свободно");
}

#[test]
fn two_windows_do_not_write_one_file() {
    let folder = Folder::new("two");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Slow]);
    let mut model = model(&server);
    // Чтобы первое качалось дольше, чем второе ждёт.
    model.files[0].bytes = SIZE as u64;
    let slow = Server::new(content().repeat(20), vec![Manner::Slow]);
    let mut long = model.clone();
    long.files[0].url = format!("{}/weights", slow.address);
    long.files[0].bytes = 20 * SIZE as u64;
    let first = store.download(&long, || {}).unwrap();
    wait_for_bytes(&first, 1);
    let second = store.download(&model, || {}).unwrap();
    assert!(matches!(wait(&second), Err(StoreError::Busy)));
}

#[test]
fn a_server_without_ranges_starts_over() {
    let folder = Folder::new("ranges");
    let store = Store::new(folder.0.clone());
    let server = Server::new(
        content(),
        vec![Manner::Drops(700_000), Manner::ForgetsRange],
    );
    let model = model(&server);
    let download = store.download(&model, || {}).unwrap();
    let path = wait(&download).unwrap();
    assert_eq!(fs::read(path.join("weights")).unwrap(), content());
    assert_eq!(download.progress().0, SIZE as u64);
}

#[test]
fn a_damaged_file_is_not_accepted() {
    let folder = Folder::new("damaged");
    let store = Store::new(folder.0.clone());
    let mut wrong = content();
    wrong[SIZE / 2] ^= 1;
    let server = Server::new(wrong, vec![Manner::Honest]);
    let model = model(&server);
    let outcome = wait(&store.download(&model, || {}).unwrap());
    assert!(matches!(outcome, Err(StoreError::Damaged(name)) if name == "weights"));
    assert_eq!(store.presence(&model), Presence::Absent);
}

#[test]
fn a_missing_file_fails_at_once() {
    let folder = Folder::new("missing");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Status("404 Not Found")]);
    let outcome = wait(&store.download(&model(&server), || {}).unwrap());
    let error = outcome.unwrap_err().to_string();
    assert!(error.contains("404"), "{error}");
    assert_eq!(server.asked().len(), 1);
}

#[test]
fn a_full_disk_is_noticed_beforehand() {
    let folder = Folder::new("space");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Honest]);
    let mut model = model(&server);
    model.files[0].bytes = 1 << 60;
    let outcome = wait(&store.download(&model, || {}).unwrap());
    assert!(matches!(outcome, Err(StoreError::NoSpace { .. })));
    assert_eq!(server.asked().len(), 0);
}

#[test]
fn removing_takes_only_its_own_files() {
    let folder = Folder::new("remove");
    let store = Store::new(folder.0.clone());
    let server = Server::new(content(), vec![Manner::Honest]);
    let model = model(&server);
    let path = wait(&store.download(&model, || {}).unwrap()).unwrap();
    fs::write(path.join("notes.txt"), "чужое").unwrap();
    store.remove(&model).unwrap();
    assert_eq!(store.presence(&model), Presence::Absent);
    assert!(path.join("notes.txt").exists());
    fs::remove_file(path.join("notes.txt")).unwrap();
    store.remove(&model).unwrap();
    assert!(!path.exists());
    // Удалять отсутствующее не ошибка.
    store.remove(&model).unwrap();
}

/// Настоящий сервер: маленькие файлы первой модели каталога.
#[test]
#[ignore = "нужна сеть: cargo test -p model-store -- --ignored"]
fn the_real_catalogue_downloads() {
    let folder = Folder::new("real");
    let store = Store::new(folder.0.clone());
    for mut model in model_store::Catalogue::built_in().unwrap().speech {
        model.files.retain(|file| file.bytes < 10_000_000);
        wait(&store.download(&model, || {}).unwrap()).unwrap();
        assert_eq!(store.presence(&model), Presence::Ready);
    }
}
