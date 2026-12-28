//! Именованный канал. Кого в него пускать, решает система по правам, с которыми канал завели: это тот же пользователь этого же
//! компьютера и не песочница. Остальных она отклоняет сама, и дверь о них не узнаёт.
//!
//! Находят канал по файлу в личной папке: так же, как сокет, и по такому же пути. Почему файл, а не само имя, — в крейте `pipes`.
use super::{LocalPlace, seating::seat};
use crate::{
    book::Way,
    door::Shared,
    listener::{Listening, OpenError},
    patience::{Socket, Watch},
};
use pipes::{PipeEnd, Sign};
use std::{
    io,
    net::Shutdown,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Имя канала — внутри файла, а не само имя файла: сокет здесь никто не ждёт.
pub(super) const EXTENSION: &str = "pipe";

/// Открытый локальный канал. Отпустили — ни файла, ни канала больше нет, а пришедшие через него отключены.
pub struct LocalDoor {
    /// Кончается первым: пока файл держат, клиенты верят, что канал под этим именем наш.
    sign: Option<Sign>,
    /// Слушатель кончается раньше, чем рвут связи: иначе успел бы войти ещё один.
    listening: Option<Listening>,
    path: PathBuf,
    door: Arc<Shared>,
}

impl LocalDoor {
    /// Файл с именем канала.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for LocalDoor {
    fn drop(&mut self) {
        self.sign = None;
        self.listening = None;
        self.door.book().end_way(Way::Local);
    }
}

pub(crate) fn open(door: &Arc<Shared>, place: &LocalPlace) -> Result<LocalDoor, OpenError> {
    let path = place.folder.join(&place.name);
    let (listener, sign) = pipes::open(&path)?;
    let listener = Arc::new(listener);
    let (accepting, guests) = (Arc::clone(&listener), Arc::clone(door));
    let accept = move |is_over: &AtomicBool| {
        let accepted = accepting.accept()?;
        if let Some(guest) = accepted.filter(|_| !is_over.load(Ordering::Acquire)) {
            seat(&guests, guest);
        }
        Ok(())
    };
    let knock = move || {
        listener.stop();
        true
    };
    Ok(LocalDoor {
        sign: Some(sign),
        listening: Some(Listening::start(Way::Local, accept, knock)?),
        path,
        door: Arc::clone(door),
    })
}

impl From<pipes::OpenError> for OpenError {
    fn from(error: pipes::OpenError) -> Self {
        match error {
            pipes::OpenError::Taken => Self::Taken,
            pipes::OpenError::NotPrivate(folder) => Self::NotPrivate(folder),
            pipes::OpenError::Io(error) => Self::Io(error),
        }
    }
}

impl Socket for PipeEnd {
    fn twin(&self) -> io::Result<Self> {
        Ok(self.clone())
    }

    fn set_reading_limit(&self, limit: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(limit);
        Ok(())
    }

    fn set_writing_limit(&self, limit: Option<Duration>) -> io::Result<()> {
        self.set_write_timeout(limit);
        Ok(())
    }

    /// Половины у канала нет: закрывают его целиком. Посланное до этого собеседник дочитает.
    fn shut(&self, _: Shutdown) -> io::Result<()> {
        self.cut();
        Ok(())
    }

    /// Ждать нечего и [`Watch::UntilGone`]: спрашивают о нём, когда сказанное кончилось, а здесь это и есть уход.
    fn is_hung_up(&self, _: Watch) -> bool {
        self.is_left()
    }
}
