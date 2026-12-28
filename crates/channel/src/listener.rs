//! Слушатель: поток, который принимает подключения, пока его не остановят.
use crate::{book::Way, record};
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// Почему канал не открылся.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error("another program already listens there")]
    Taken,
    /// В папку, куда есть вход чужим, канал не кладут. В Windows прав произвольной папки не узнать, и верят там одной личной.
    #[cfg_attr(
        not(windows),
        error("the folder {} is open to other users of this computer", .0.display())
    )]
    #[cfg_attr(
        windows,
        error(
            "the folder {} may be open to other users of this computer: choose one inside your \
             personal folder, %LOCALAPPDATA%",
            .0.display()
        )
    )]
    NotPrivate(PathBuf),
    /// Имя сокета длиннее, чем берёт система. Лечит это папка покороче.
    #[error(
        "the path {} takes {bytes} bytes, and a socket of this system takes {most} at most: \
         choose a shorter folder",
        path.display()
    )]
    TooLong {
        path: PathBuf,
        bytes: usize,
        most: usize,
    },
    /// На этой системе такого канала пока нет.
    #[error("this system has no local channel for programs yet")]
    NoSuchChannel,
    #[error(transparent)]
    Io(#[from] io::Error),
}

/// Сколько молчать, когда система не даёт принять подключение: чаще всего у программы кончились открытые файлы. Не настройка:
/// без передышки поток занял бы ядро процессора целиком.
const AFTER_FAILURE: Duration = Duration::from_millis(100);

/// Принимает подключения. Кончается вместе с этим значением.
pub(crate) struct Listening {
    way: Way,
    is_over: Arc<AtomicBool>,
    /// Будит поток, который ждёт подключения: стучится к нему сам. `false` — не вышло.
    knock: Box<dyn Fn() -> bool + Send + Sync>,
    thread: Option<JoinHandle<()>>,
}

impl Listening {
    /// `accept` ждёт одного подключения и начинает с ним разговор. Когда пора заканчивать, он узнаёт из `is_over`.
    pub fn start(
        way: Way,
        mut accept: impl FnMut(&AtomicBool) -> io::Result<()> + Send + 'static,
        knock: impl Fn() -> bool + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let is_over = Arc::new(AtomicBool::new(false));
        let over = Arc::clone(&is_over);
        let listening = move || {
            while !over.load(Ordering::Acquire) {
                if accept(&over).is_err() && !over.load(Ordering::Acquire) {
                    record::accept_failed(way);
                    thread::sleep(AFTER_FAILURE);
                }
            }
        };
        let thread = thread::Builder::new()
            .name("door-listener".to_owned())
            .spawn(listening)?;
        record::opened(way);
        Ok(Self {
            way,
            is_over,
            knock: Box::new(knock),
            thread: Some(thread),
        })
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Release);
        let is_awake = (self.knock)();
        if let Some(thread) = self.thread.take().filter(|_| is_awake)
            && thread.join().is_err()
        {
            eprintln!("Поток, принимавший подключения, упал раньше, чем его остановили");
        }
        record::closed(self.way);
    }
}
