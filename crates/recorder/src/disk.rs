//! Приёмник на диске: своя очередь и свой поток. Собирающий поток только кладёт готовую главу в очередь;
//! полна она — глава пропущена и посчитана. Диска не ждёт никто, кроме самого пишущего потока.
mod files;
mod former;
mod marks;
mod pins;
mod telling;
mod writer;

use crate::{
    chapter::Opening,
    coverage::FileNumber,
    entry::Period,
    forms::named_kinds,
    fragments::{FragmentId, Holds},
    settings::{Disk, Settings},
    storage::Storages,
    trigger::DISK_WRITER,
};
pub(crate) use files::{is_journal_file, run_and_number, run_name};
pub(crate) use former::FormerFolder;
pub(crate) use marks::{Marks, Missed};
pub use pins::KeptBefore;
use serde::Serialize;
use std::{
    collections::VecDeque,
    fmt, io,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use writer::Writer;

/// Готовая глава на пути к диску.
pub(crate) struct Parcel {
    pub content: Vec<u8>,
    pub records: u64,
    pub period: Period,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sent {
    Queued,
    /// Очередь полна: глава посчитана пропущенной.
    Skipped,
}

named_kinds! {
    /// Что происходит с записью на диск.
    pub enum DiskState {
        Off = "off",
        /// Включена, но папка не названа.
        NoFolder = "no_folder",
        Writing = "writing",
        /// Диск не успевает: часть записей пропущена.
        Behind = "behind",
        /// Квота занята закреплёнными фрагментами: новое пропускается, пока их не освободят.
        QuotaHeld = "quota_held",
        /// В папку пишет другая программа. Запись пробует снова: та может и закончить.
        FolderBusy = "folder_busy",
        /// На носителе кончилось место.
        StorageFull = "storage_full",
        /// Хранилище отказало. Запись пробует снова.
        Failed = "failed",
        /// Отведённое время записи вышло.
        Finished = "finished",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiskStatus {
    pub state: DiskState,
    pub folder: Option<PathBuf>,
    /// Весь журнал в папке, вместе с прошлыми запусками. Отметки о сбережённом не в счёт.
    pub used_bytes: u64,
    pub quota_bytes: u64,
    pub free_bytes: Option<u64>,
    /// Записано этим запуском, уже сжатым.
    pub written_bytes: u64,
    pub written_records: u64,
    /// Пропущено по вине диска: очереди, отказа или квоты.
    pub skipped_records: u64,
    /// Вытеснено из колец раньше, чем их успели забрать для диска: самое большее столько.
    pub displaced_records: u64,
    pub queued_bytes: u64,
    pub removed_files: u64,
    /// Файлы, которые не удалось удалить: их держит кто-то другой.
    pub stuck_files: u64,
    /// Вид последнего отказа хранилища. Пути в нём нет.
    pub last_failure: Option<String>,
    /// Какую долю времени пишущий поток занят, в тысячных.
    pub busy_permille: u32,
    /// Моменты, сбережённые в прошлые запуски: их файлы в папке не стирают, пока не разрешат забыть. Пусто и до первой записи: папку
    /// ради одного этого не открывают.
    pub kept_before: Vec<KeptBefore>,
    /// Моменты, которые человек сберёг, а на диске это не отмечено: перезапуска они не переживут. Не вышло поставить отметку — её пробуют
    /// снова, пока не встанет. Не поместилась сама запись — отмечать нечего. Считают сразу по всем папкам этого запуска.
    pub unmarked: Vec<FragmentId>,
}

impl DiskStatus {
    pub(crate) fn resting(state: DiskState, settings: &Disk) -> Self {
        Self {
            state,
            folder: settings.folder.clone(),
            used_bytes: 0,
            quota_bytes: settings.quota_bytes,
            free_bytes: None,
            written_bytes: 0,
            written_records: 0,
            skipped_records: 0,
            displaced_records: 0,
            queued_bytes: 0,
            removed_files: 0,
            stuck_files: 0,
            last_failure: None,
            busy_permille: 0,
            kept_before: Vec::new(),
            unmarked: Vec::new(),
        }
    }
}

struct Line {
    parcels: VecDeque<Parcel>,
    bytes: usize,
    /// Просьба стереть прошлые файлы.
    is_clearing: bool,
    /// Сколько раз человек менял закреплённое и сколько из этого пишущий поток уже разобрал. Что отметить не вышло, названо в
    /// [`waiting`](Marks::waiting), и поток вернётся к этому сам.
    pin_changes: u64,
    pins_settled: u64,
    /// Закрепления прошлых запусков, которые разрешили забыть: имена их файлов.
    forgotten: Vec<String>,
    is_closing: bool,
    /// Поток закончил и отпустил файлы.
    is_closed: bool,
    /// Пропущенное из-за полной очереди, о чём ещё не сказано в файле.
    skipped: Option<(u64, Period)>,
    marks: Marks,
    status: DiskStatus,
}

/// Общее у очереди и пишущего потока. Под замком нет ни файлов, ни сжатия.
struct Desk {
    line: Mutex<Line>,
    changed: Condvar,
}

impl Desk {
    /// Под замком только перекладывают готовое: упавший поток не мог оставить очередь испорченной.
    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Кто и откуда пишет: общее для всех файлов одного запуска программы.
#[derive(Clone)]
pub(crate) struct Run {
    pub storages: Arc<dyn Storages>,
    /// Начало имени каждого файла.
    pub name: Arc<str>,
    /// Файлы нумеруются через перезапуски приёмника: два с одним именем не встретятся.
    pub next_file: Arc<AtomicU64>,
    pub opening: Opening,
    pub holds: Holds,
    pub missed: Missed,
}

impl Run {
    /// Завёл ли этот запуск хоть один файл, в какой бы то ни было папке.
    fn has_files(&self) -> bool {
        self.next_file.load(Ordering::Relaxed) > FileNumber::FIRST.0
    }
}

pub(crate) struct DiskSink {
    desk: Arc<Desk>,
    queue_bytes: usize,
}

impl DiskSink {
    /// Папку не создаёт и ничего в ней не пишет, пока нет записей. `predecessor` — прежний приёмник той же
    /// папки: пока он дописывает своё, новый её не трогает, иначе квоту каждый считал бы за себя.
    pub fn start(
        folder: PathBuf,
        settings: &Settings,
        run: Run,
        predecessor: Option<Watching>,
    ) -> io::Result<Self> {
        let disk = settings.disk.clone();
        let desk = Arc::new(Desk {
            line: Mutex::new(Line {
                parcels: VecDeque::new(),
                bytes: 0,
                is_clearing: false,
                // Просьбу мог не исполнить прежний приёмник этой папки: новый начинает с неё.
                pin_changes: 1,
                pins_settled: 0,
                forgotten: Vec::new(),
                is_closing: false,
                is_closed: false,
                skipped: None,
                marks: Marks::default(),
                status: DiskStatus::resting(DiskState::Writing, &disk),
            }),
            changed: Condvar::new(),
        });
        let queue_bytes = usize::try_from(disk.queue_bytes).unwrap_or(usize::MAX);
        let worker = desk.clone();
        thread::Builder::new()
            .name("recorder-disk".to_owned())
            .spawn(move || {
                trace::name_thread(&DISK_WRITER);
                let _closed = ClosedOnExit(worker.clone());
                if let Some(predecessor) = predecessor {
                    predecessor.wait_until_idle(Duration::MAX);
                }
                Writer::new(folder, disk, run).work(&worker);
            })?;
        Ok(Self { desk, queue_bytes })
    }

    /// Кладёт главу в очередь или считает её пропущенной. Не ждёт никогда.
    pub fn send(&self, parcel: Parcel) -> Sent {
        let mut line = self.desk.line();
        let bytes = parcel.content.len();
        // Одна глава проходит всегда, даже если она больше очереди: иначе такая не прошла бы никогда.
        let is_full = line.bytes > 0 && line.bytes + bytes > self.queue_bytes;
        if is_full || line.is_closed {
            line.status.skipped_records += parcel.records;
            line.status.state = match line.status.state {
                DiskState::Writing => DiskState::Behind,
                worse => worse,
            };
            line.skipped = Some(match line.skipped {
                None => (parcel.records, parcel.period),
                Some((records, period)) => (records + parcel.records, period.joined(parcel.period)),
            });
            return Sent::Skipped;
        }
        line.bytes += bytes;
        line.parcels.push_back(parcel);
        drop(line);
        self.desk.changed.notify_all();
        Sent::Queued
    }

    pub fn status(&self) -> DiskStatus {
        let line = self.desk.line();
        DiskStatus {
            queued_bytes: line.bytes as u64,
            ..line.status.clone()
        }
    }

    pub fn marks(&self) -> Marks {
        self.desk.line().marks.clone()
    }

    /// Просит стереть всё, кроме нынешнего файла и закреплённого.
    pub fn clear(&self) {
        self.desk.line().is_clearing = true;
        self.desk.changed.notify_all();
    }

    /// Закрепили, оставили или отпустили фрагмент: на диске должно стать так же.
    pub fn pins_changed(&self) {
        self.desk.line().pin_changes += 1;
        self.desk.changed.notify_all();
    }

    /// Разрешает забыть момент из прошлого запуска. `false` — такого не держат.
    pub fn forget_kept_before(&self, name: &str) -> bool {
        let mut line = self.desk.line();
        let is_known = line.status.kept_before.iter().any(|own| own.name == name);
        if is_known {
            line.forgotten.push(name.to_owned());
            line.pin_changes += 1;
            drop(line);
            self.desk.changed.notify_all();
        }
        is_known
    }

    /// Просит дописать очередь и закончить. Сама просьба ничего не ждёт.
    pub fn ask_to_close(&self) {
        self.desk.line().is_closing = true;
        self.desk.changed.notify_all();
    }

    /// Тот, кто ждёт диск, не держа приёмник.
    pub fn watching(&self) -> Watching {
        Watching(self.desk.clone())
    }
}

/// Ждёт пишущий поток со стороны.
#[derive(Clone)]
pub(crate) struct Watching(Arc<Desk>);

impl Watching {
    /// Ждёт, пока всё отданное записано, но не дольше `patience`. Приёмник, которого просили закончить,
    /// ждут до закрытия файла: после него он ещё удаляет старые. `false` — диск не успел.
    pub fn wait_until_idle(&self, patience: Duration) -> bool {
        self.wait(patience, |line| {
            let is_idle = line.bytes == 0 && line.pin_changes == line.pins_settled;
            line.is_closed || (is_idle && !line.is_closing)
        })
    }

    /// Закончил ли приёмник: ни писать, ни менять в папке он больше ничего не будет.
    pub fn is_over(&self) -> bool {
        self.0.line().is_closed
    }

    fn wait(&self, patience: Duration, is_done: impl Fn(&Line) -> bool) -> bool {
        // `None` — срока нет: столько часы не насчитают.
        let deadline = Instant::now().checked_add(patience);
        let mut line = self.0.line();
        loop {
            if is_done(&line) {
                return true;
            }
            let left = deadline.map_or(patience, |deadline| {
                deadline.saturating_duration_since(Instant::now())
            });
            if left.is_zero() {
                return false;
            }
            let waited = self.0.changed.wait_timeout(line, left);
            line = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// Отмечает конец потока, даже если чужое хранилище уронило его: ждать закрытия вечно никто не станет.
struct ClosedOnExit(Arc<Desk>);

impl Drop for ClosedOnExit {
    fn drop(&mut self) {
        let mut line = self.0.line();
        line.is_closed = true;
        line.parcels.clear();
        line.bytes = 0;
        if thread::panicking() {
            line.status.state = DiskState::Failed;
            line.status.last_failure = Some("хранилище уронило пишущий поток".to_owned());
        }
        drop(line);
        self.0.changed.notify_all();
    }
}

impl DiskState {
    /// Включён ли приёмник, даже если ему сейчас трудно.
    pub fn is_active(self) -> bool {
        match self {
            Self::Off | Self::NoFolder | Self::Finished => false,
            Self::Writing
            | Self::Behind
            | Self::QuotaHeld
            | Self::FolderBusy
            | Self::StorageFull
            | Self::Failed => true,
        }
    }
}

impl fmt::Display for DiskState {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
