//! Скачивание модели: докачка с места обрыва, сверка суммы, отмена.
use crate::{
    catalogue::{Model, RemoteFile},
    error::{Result, StoreError},
    store::{done, is_ready, partial},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Seek, SeekFrom, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use ureq::{
    Agent,
    http::{StatusCode, header},
};

/// Сколько ждать соединения и начала ответа.
const CONNECT_PATIENCE: Duration = Duration::from_secs(20);
/// Сколько ждать, если данные вдруг перестали идти.
const READ_PATIENCE: Duration = Duration::from_secs(30);
/// Паузы между попытками. Удачно скачанный кусок начинает счёт заново.
const PAUSES: [Duration; 5] = [
    Duration::from_millis(200),
    Duration::from_secs(1),
    Duration::from_secs(3),
    Duration::from_secs(6),
    Duration::from_secs(12),
];
/// Сколько ждать, пока папку отпустит прошлое скачивание.
const LOCK_PATIENCE: Duration = Duration::from_secs(3);
/// Как быстро отмена прерывает ожидание.
const CANCEL_CHECK: Duration = Duration::from_millis(50);
/// Столько скачанного самое большее ждёт дороги на диск. Копилось бы без предела — последняя запись гигабайтов длилась бы минуты, и всё это время о скачивании не было бы
/// слышно ничего.
const SYNC_EVERY: u64 = 64 << 20;
/// Как часто сообщать о продвижении.
const REPORT_EVERY: Duration = Duration::from_millis(100);
const CHUNK: usize = 256 << 10;
/// Столько места остаётся на диске нетронутым.
const SPARE_SPACE: u64 = 256 << 20;

/// Идущее скачивание. Если его бросить, оно остановится; скачанное останется на диске.
#[must_use = "без этого значения скачивание сразу остановится"]
#[derive(Debug)]
pub struct Download {
    shared: Arc<Shared>,
    total: u64,
}

#[derive(Debug, Default)]
struct Shared {
    done: AtomicU64,
    is_cancelled: AtomicBool,
    awaits_network: AtomicBool,
    outcome: Mutex<Option<Result<Fetched>>>,
}

/// Скачанная и сверенная модель. Имён у её файлов ещё нет: их даёт [`publish`](Self::publish). Пока она не на месте, в её папку никто другой не
/// пишет. Бросили — скачанное остаётся, и в другой раз его только сверят.
#[derive(Debug)]
#[must_use = "модели ещё нет на месте"]
pub struct Fetched {
    folder: PathBuf,
    /// Недокачанное имя и настоящее.
    files: Vec<(PathBuf, PathBuf)>,
    /// Замок папки. Уходит последним.
    _lock: File,
}

impl Fetched {
    /// Даёт файлам настоящие имена. Ответ — папка с готовой моделью.
    pub fn publish(self) -> Result<PathBuf> {
        for (draft, place) in &self.files {
            fs::rename(draft, place).map_err(|source| StoreError::Disk {
                path: place.clone(),
                source,
            })?;
        }
        Ok(self.folder)
    }
}

impl Download {
    pub(crate) fn start(
        folder: PathBuf,
        model: Model,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<Self> {
        let total = model.bytes();
        let shared = Arc::new(Shared::default());
        let ready = model.files.iter().map(|file| done(&folder, file)).sum();
        shared.done.store(ready, Ordering::Relaxed);
        let worker = Worker {
            agent: agent(),
            folder: folder.clone(),
            shared: shared.clone(),
            on_change,
            reported: Instant::now(),
        };
        thread::Builder::new()
            .name("model-download".into())
            .spawn(move || worker.run(&model))
            .map_err(|source| StoreError::Disk {
                path: folder,
                source,
            })?;
        Ok(Self { shared, total })
    }

    /// Сколько байт уже есть и сколько всего.
    pub fn progress(&self) -> (u64, u64) {
        (self.shared.done.load(Ordering::Relaxed), self.total)
    }

    /// Ждёт ли оно сети: ответа, данных или следующей попытки. Каждое такое ожидание кончается само, по своему сроку. Молчит и не ждёт — значит, завис диск.
    pub fn awaits_network(&self) -> bool {
        self.shared.awaits_network.load(Ordering::Relaxed)
    }

    /// Чем кончилось; ответ отдаётся один раз. При успехе модели осталось встать на место.
    pub fn poll(&self) -> Option<Result<Fetched>> {
        let outcome = self.shared.outcome.lock();
        outcome.unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.shared.is_cancelled.store(true, Ordering::Relaxed);
    }
}

fn agent() -> Agent {
    let config = Agent::config_builder()
        // Срок нужен каждому шагу: без него шаг ждал бы вечно, а снаружи это неотличимо от честного ожидания.
        .timeout_resolve(Some(CONNECT_PATIENCE))
        .timeout_connect(Some(CONNECT_PATIENCE))
        .timeout_send_request(Some(CONNECT_PATIENCE))
        .timeout_recv_response(Some(CONNECT_PATIENCE))
        .timeout_per_read(Some(READ_PATIENCE))
        // Коды ответа разбираются здесь: у докачки они разные.
        .http_status_as_error(false)
        .build();
    Agent::new_with_config(config)
}

/// Почему кусок не дошёл.
enum Trouble {
    /// Стоит попробовать ещё раз.
    Passing(String),
    Fatal(StoreError),
    Cancelled,
}

struct Worker<F> {
    agent: Agent,
    folder: PathBuf,
    shared: Arc<Shared>,
    on_change: F,
    reported: Instant,
}

/// Недокачанный файл и сумма того, что в нём уже есть.
struct Part {
    path: PathBuf,
    file: File,
    bytes: u64,
    /// Сколько из них диск ещё мог и не записать.
    unsynced: u64,
    sum: Sha256,
}

impl<F: Fn()> Worker<F> {
    fn run(mut self, model: &Model) {
        // Ответа ждут, и упавший поток обязан ответить тоже: иначе ждали бы вечно. Слова паники уже в потоке ошибок.
        let fetched = catch_unwind(AssertUnwindSafe(|| self.fetch_all(model)));
        let outcome = match fetched {
            Ok(Ok(fetched)) => Ok(fetched),
            Ok(Err(Trouble::Fatal(error))) => Err(error),
            // Отменивший ответа не ждёт. Временная беда сюда не доходит.
            Ok(Err(Trouble::Cancelled | Trouble::Passing(_))) => return,
            Err(_) => Err(StoreError::Crashed),
        };
        let slot = self.shared.outcome.lock();
        *slot.unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        (self.on_change)();
    }

    fn fetch_all(&mut self, model: &Model) -> Result<Fetched, Trouble> {
        fs::create_dir_all(&self.folder).map_err(|source| disk(&self.folder, source))?;
        // Папку держит одно окно программы. Замок исчезает сам, даже если программа упадёт.
        let folder = File::open(&self.folder).map_err(|source| disk(&self.folder, source))?;
        self.lock(&folder)?;
        self.check_space(model)?;
        let mut files = Vec::new();
        for file in &model.files {
            if !is_ready(&self.folder, file) {
                let draft = self.fetch(file)?;
                files.push((draft, self.folder.join(&file.name)));
            }
        }
        Ok(Fetched {
            folder: self.folder.clone(),
            files,
            _lock: folder,
        })
    }

    fn lock(&self, folder: &File) -> Result<(), Trouble> {
        let start = Instant::now();
        loop {
            match folder.try_lock() {
                Ok(()) => return Ok(()),
                // Только что отменённое скачивание отпускает папку не мгновенно.
                Err(TryLockError::WouldBlock) if start.elapsed() < LOCK_PATIENCE => {
                    self.sleep(CANCEL_CHECK)?;
                }
                Err(TryLockError::WouldBlock) => return Err(Trouble::Fatal(StoreError::Busy)),
                Err(TryLockError::Error(source)) => return Err(disk(&self.folder, source)),
            }
        }
    }

    fn check_space(&self, model: &Model) -> Result<(), Trouble> {
        let ready: u64 = model
            .files
            .iter()
            .map(|file| done(&self.folder, file))
            .sum();
        let needed = model.bytes() - ready + SPARE_SPACE;
        let disk_state = rustix::fs::statvfs(&self.folder)
            .map_err(|error| disk(&self.folder, io::Error::from(error)))?;
        let free = disk_state.f_bavail * disk_state.f_frsize;
        if free < needed {
            return Err(Trouble::Fatal(StoreError::NoSpace { needed, free }));
        }
        Ok(())
    }

    /// Скачивает файл и сверяет сумму. Ответ — где он лежит.
    fn fetch(&mut self, file: &RemoteFile) -> Result<PathBuf, Trouble> {
        let mut part = self.open_part(file)?;
        let mut failures = 0;
        while part.bytes < file.bytes {
            // Попытка за попыткой без единого байта — тоже работа, а не молчание.
            (self.on_change)();
            let before = part.bytes;
            match self.fetch_rest(file, &mut part) {
                Ok(()) => {}
                Err(Trouble::Passing(reason)) => {
                    failures = if part.bytes > before { 0 } else { failures + 1 };
                    let Some(pause) = PAUSES.get(failures) else {
                        return Err(Trouble::Fatal(StoreError::Network {
                            file: file.name.clone(),
                            reason,
                        }));
                    };
                    self.over_network(|| self.sleep(*pause))?;
                }
                Err(trouble) => return Err(trouble),
            }
        }
        self.accept(file, part)
    }

    /// Открывает недокачанный файл и досчитывает сумму того, что в нём есть.
    fn open_part(&mut self, file: &RemoteFile) -> Result<Part, Trouble> {
        let path = partial(&self.folder, file);
        let options = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path);
        let mut opened = options.map_err(|source| disk(&path, source))?;
        let mut sum = Sha256::new();
        let mut bytes = 0;
        let mut chunk = vec![0; CHUNK];
        loop {
            self.check_cancelled()?;
            let read = opened.read(&mut chunk);
            let count = read.map_err(|source| disk(&path, source))?;
            if count == 0 {
                break;
            }
            sum.update(&chunk[..count]);
            bytes += count as u64;
            // Сверять скачанные гигабайты долго.
            self.report();
        }
        let mut part = Part {
            path,
            file: opened,
            bytes,
            unsynced: 0,
            sum,
        };
        if part.bytes > file.bytes {
            part.restart()?;
        }
        Ok(part)
    }

    /// Один запрос: всё, чего не хватает до конца файла.
    fn fetch_rest(&mut self, file: &RemoteFile, part: &mut Part) -> Result<(), Trouble> {
        let mut request = self.agent.get(&file.url);
        if part.bytes > 0 {
            request = request.header(header::RANGE, format!("bytes={}-", part.bytes));
        }
        let passing = |error: ureq::Error| Trouble::Passing(error.to_string());
        let response = self.over_network(|| request.call()).map_err(passing)?;
        match response.status() {
            StatusCode::PARTIAL_CONTENT => {}
            // Сервер не умеет продолжать и прислал всё сначала.
            StatusCode::OK => {
                // Пока он думал, скачивать могли и передумать. Скачанное раньше ещё пригодится.
                self.check_cancelled()?;
                self.shared.done.fetch_sub(part.bytes, Ordering::Relaxed);
                part.restart()?;
            }
            status if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS => {
                return Err(Trouble::Passing(format!("сервер ответил {status}")));
            }
            status => {
                return Err(Trouble::Fatal(StoreError::Network {
                    file: file.name.clone(),
                    reason: format!("сервер ответил {status}"),
                }));
            }
        }
        // Лишнее сервер прислать может, а на диск оно не попадёт.
        let mut body = response
            .into_body()
            .into_reader()
            .take(file.bytes - part.bytes);
        let mut chunk = vec![0; CHUNK];
        while part.bytes < file.bytes {
            self.check_cancelled()?;
            let count = self.over_network(|| body.read(&mut chunk));
            let count = count.map_err(|error| Trouble::Passing(error.to_string()))?;
            if count == 0 {
                return Err(Trouble::Passing("связь оборвалась".into()));
            }
            part.append(&chunk[..count])?;
            self.shared.done.fetch_add(count as u64, Ordering::Relaxed);
            self.report();
        }
        Ok(())
    }

    /// Ждёт сети и говорит об этом тем, кто ждёт его.
    fn over_network<Answer>(&self, ask: impl FnOnce() -> Answer) -> Answer {
        let awaits = &self.shared.awaits_network;
        awaits.store(true, Ordering::Relaxed);
        let answer = ask();
        awaits.store(false, Ordering::Relaxed);
        answer
    }

    /// Рассказывает о себе, но не слишком часто.
    fn report(&mut self) {
        if self.reported.elapsed() >= REPORT_EVERY {
            self.reported = Instant::now();
            (self.on_change)();
        }
    }

    fn accept(&self, file: &RemoteFile, part: Part) -> Result<PathBuf, Trouble> {
        let sum: String = part
            .sum
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if sum != file.sha256 {
            // Докачивать испорченное бессмысленно: в следующий раз надо начать сначала.
            fs::remove_file(&part.path).map_err(|source| disk(&part.path, source))?;
            self.shared.done.fetch_sub(part.bytes, Ordering::Relaxed);
            return Err(Trouble::Fatal(StoreError::Damaged(file.name.clone())));
        }
        // Имя обещает, что внутри всё на месте, поэтому сначала данные доходят до диска.
        let synced = part.file.sync_all();
        synced.map_err(|source| disk(&part.path, source))?;
        Ok(part.path)
    }

    fn sleep(&self, pause: Duration) -> Result<(), Trouble> {
        let start = Instant::now();
        while start.elapsed() < pause {
            self.check_cancelled()?;
            thread::sleep(CANCEL_CHECK.min(pause));
        }
        Ok(())
    }

    fn check_cancelled(&self) -> Result<(), Trouble> {
        if self.shared.is_cancelled.load(Ordering::Relaxed) {
            Err(Trouble::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl Part {
    fn restart(&mut self) -> Result<(), Trouble> {
        let start = self.file.set_len(0);
        let start = start.and_then(|()| self.file.seek(SeekFrom::Start(0)));
        start.map_err(|source| disk(&self.path, source))?;
        self.bytes = 0;
        self.unsynced = 0;
        self.sum = Sha256::new();
        Ok(())
    }

    fn append(&mut self, chunk: &[u8]) -> Result<(), Trouble> {
        let written = self.file.write_all(chunk);
        written.map_err(|source| disk(&self.path, source))?;
        self.sum.update(chunk);
        self.bytes += chunk.len() as u64;
        self.unsynced += chunk.len() as u64;
        if self.unsynced >= SYNC_EVERY {
            let synced = self.file.sync_data();
            synced.map_err(|source| disk(&self.path, source))?;
            self.unsynced = 0;
        }
        Ok(())
    }
}

fn disk(path: &Path, source: io::Error) -> Trouble {
    Trouble::Fatal(StoreError::Disk {
        path: path.to_owned(),
        source,
    })
}
