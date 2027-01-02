//! Диск, который молчит. Зависший накопитель не отвечает ни «да», ни «нет», а вызов системы к нему не прервать: поток, который просил, стоит вместе с ним. Поэтому каждый файл ведёт свой
//! поток, а запись ждёт ответа до срока. Не дождалась — для неё это такой же отказ, как и любой другой: сказанное ещё в памяти и ложится в новый файл.
//!
//! Пока просьба висит, к этому файлу больше не обращаются. Ответит диск потом — файл снова годится: что в нём есть на самом деле, видно по его длине.
use super::{
    draft::{self, Disk, DiskFile},
    shelf::{self, SILENT},
};
use free_place::FileIdentity;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

const NAME: &str = "fasticreator-recording-disk";

/// Как часто ждущий смотрит, не стало ли времени меньше. Не настройка: на ответ диска это не влияет.
const LOOKS_EVERY: Duration = Duration::from_millis(50);

/// Сколько ждать диска. Копия — тот же срок: укоротить его можно и тогда, когда уже ждут.
#[derive(Clone, Debug)]
pub(super) struct Patience(Arc<AtomicU64>);

impl Patience {
    pub(super) fn of(within: Duration) -> Self {
        Self(Arc::new(AtomicU64::new(millis(within))))
    }

    /// Терпения становится только меньше.
    pub(super) fn shortens(&self, within: Duration) {
        self.0.fetch_min(millis(within), Ordering::AcqRel);
    }

    pub(super) fn within(&self) -> Duration {
        Duration::from_millis(self.0.load(Ordering::Acquire))
    }

    fn wait_for<T>(&self, told: &mpsc::Receiver<io::Result<T>>) -> io::Result<T> {
        let since = Instant::now();
        loop {
            let left = self.within().saturating_sub(since.elapsed());
            match told.recv_timeout(left.min(LOOKS_EVERY)) {
                Ok(answer) => return answer,
                Err(RecvTimeoutError::Timeout) if left.is_zero() => return Err(silent()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(broke()),
            }
        }
    }
}

fn millis(within: Duration) -> u64 {
    u64::try_from(within.as_millis()).unwrap_or(u64::MAX)
}

/// Тот же диск, но ждут его до срока.
pub(super) struct PatientDisk {
    disk: Arc<dyn Disk>,
    patience: Patience,
}

impl PatientDisk {
    pub(super) fn new(disk: Arc<dyn Disk>, patience: Patience) -> Self {
        Self { disk, patience }
    }

    /// Спрашивает диск в стороне. `late` достаётся ответ, которого уже не ждут.
    fn ask<T: Send + 'static>(
        &self,
        ask: impl FnOnce(&dyn Disk) -> io::Result<T> + Send + 'static,
        late: impl FnOnce(T) + Send + 'static,
    ) -> io::Result<T> {
        let disk = Arc::clone(&self.disk);
        // Ответ отдают из рук в руки: в очереди он достался бы никому.
        let (tell, told) = mpsc::sync_channel(0);
        let asking = move || {
            if let Err(mpsc::SendError(Ok(answer))) = tell.send(ask(&*disk)) {
                late(answer);
            }
        };
        thread::Builder::new().name(NAME.to_owned()).spawn(asking)?;
        self.patience.wait_for(&told)
    }
}

fn broke() -> io::Error {
    io::Error::other("the disk thread broke")
}

fn silent() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, SILENT)
}

impl Disk for PatientDisk {
    fn latest_number(&self, folder: &Path) -> io::Result<u32> {
        let folder = folder.to_owned();
        self.ask(move |disk| disk.latest_number(&folder), |_| {})
    }

    fn create(&self, path: &Path) -> io::Result<Box<dyn DiskFile>> {
        let (own, late): (PathBuf, PathBuf) = (path.to_owned(), path.to_owned());
        let (file, identity) = self.ask(
            // Который это файл, спрашивают сразу же и под тем же сроком: этот вопрос тоже ходит на диск.
            move |disk| {
                let file = disk.create(&own)?;
                let identity = file.identity();
                Ok((file, identity))
            },
            // Файл завёлся, когда запись уже шла в другом. Пустым он никому не нужен.
            move |(_, identity)| {
                if identity.is_some() && FileIdentity::at(&late) == identity {
                    draft::remove(&late);
                }
            },
        )?;
        PatientFile::new(file, identity, self.patience.clone())
            .map(|file| Box::new(file) as Box<dyn DiskFile>)
    }

    fn give_name(
        &self,
        working: &Path,
        own: FileIdentity,
        project: Option<&Path>,
    ) -> io::Result<PathBuf> {
        let (working, project) = (working.to_owned(), project.map(Path::to_owned));
        self.ask(
            move |disk| disk.give_name(&working, own, project.as_deref()),
            // Об этом файле уже сказали, что он остался под рабочим именем: под ним его и предложат вернуть.
            move |named| {
                let is_own = |path: &Path| Ok(FileIdentity::at(path) == Some(own));
                if let Err(error) = shelf::take_name_away(&named, &is_own) {
                    eprintln!("{} уже под постоянным именем: {error}", named.display());
                }
            },
        )
    }

    fn identity_at(&self, path: &Path) -> io::Result<Option<FileIdentity>> {
        let path = path.to_owned();
        self.ask(move |disk| disk.identity_at(&path), |_| {})
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        let path = path.to_owned();
        self.ask(move |disk| disk.remove(&path), |()| {})
    }

    fn has_sound(&self, path: &Path) -> io::Result<bool> {
        let path = path.to_owned();
        self.ask(move |disk| disk.has_sound(&path), |_| {})
    }
}

type Deed = Box<dyn FnOnce(&mut dyn DiskFile) + Send>;

struct PatientFile {
    /// `None` — файл закрывают.
    requests: Option<mpsc::Sender<Deed>>,
    /// Поток отвечает, когда файл закрыт.
    closed: mpsc::Receiver<()>,
    patience: Patience,
    identity: Option<FileIdentity>,
    asked: AtomicU64,
    answered: Arc<AtomicU64>,
}

impl PatientFile {
    fn new(
        mut file: Box<dyn DiskFile>,
        identity: Option<FileIdentity>,
        patience: Patience,
    ) -> io::Result<Self> {
        let (requests, deeds) = mpsc::channel::<Deed>();
        let (tell_closed, closed): (SyncSender<()>, _) = mpsc::sync_channel(1);
        let serving = move || {
            for deed in deeds {
                deed(&mut *file);
            }
            drop(file);
            let _ = tell_closed.send(());
        };
        thread::Builder::new()
            .name(NAME.to_owned())
            .spawn(serving)?;
        Ok(Self {
            requests: Some(requests),
            closed,
            patience,
            identity,
            asked: AtomicU64::new(0),
            answered: Arc::default(),
        })
    }

    fn ask<T: Send + 'static>(
        &self,
        deed: impl FnOnce(&mut dyn DiskFile) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        if self.is_silent() {
            return Err(silent());
        }
        let (tell, told) = mpsc::channel();
        let answered = Arc::clone(&self.answered);
        self.asked.fetch_add(1, Ordering::AcqRel);
        let deed: Deed = Box::new(move |file| {
            let answer = deed(file);
            // Раньше ответа: получив его, сразу просят дальше.
            answered.fetch_add(1, Ordering::AcqRel);
            let _ = tell.send(answer);
        });
        let requests = self.requests.as_ref().ok_or_else(broke)?;
        requests.send(deed).map_err(|_| broke())?;
        self.patience.wait_for(&told)
    }
}

impl Drop for PatientFile {
    fn drop(&mut self) {
        let is_silent = self.is_silent();
        self.requests = None;
        if !is_silent {
            // Замок с файла уходит вместе с ним. Дальше запись могут взять другие, и держать её уже нельзя.
            match self.closed.recv_timeout(self.patience.within()) {
                Ok(()) => {}
                // Ждать дольше некого: замок уйдёт, когда диск ответит или кончится программа.
                Err(RecvTimeoutError::Timeout) => {
                    eprintln!("Диск не закрывает файл записи голоса");
                }
                Err(RecvTimeoutError::Disconnected) => {
                    eprintln!("Поток, который вёл файл записи голоса, упал");
                }
            }
        }
    }
}

impl DiskFile for PatientFile {
    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        let bytes = bytes.to_vec();
        self.ask(move |file| file.append(&bytes))
    }

    fn rewrite(&mut self, at: u64, bytes: &[u8]) -> io::Result<()> {
        let bytes = bytes.to_vec();
        self.ask(move |file| file.rewrite(at, &bytes))
    }

    fn read(&mut self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let mut found = vec![0; into.len()];
        let found = self.ask(move |file| file.read(at, &mut found).map(|()| found))?;
        into.copy_from_slice(&found);
        Ok(())
    }

    fn confirm(&mut self) -> io::Result<()> {
        self.ask(|file| file.confirm())
    }

    fn length(&mut self) -> io::Result<u64> {
        self.ask(|file| file.length())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.ask(|file| file.clear())
    }

    fn identity(&self) -> Option<FileIdentity> {
        self.identity
    }

    fn is_silent(&self) -> bool {
        self.answered.load(Ordering::Acquire) < self.asked.load(Ordering::Acquire)
    }
}
