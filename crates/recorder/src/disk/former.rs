//! Папка, куда этот запуск писал раньше: запись на диск выключили, кончилось её время или выбрали другую папку. Глав туда больше не несут, но
//! сберечь или отпустить могут и то, что в ней уже лежит.
use super::{DiskSink, Marks, Run, Watching};
use crate::settings::Settings;
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) struct FormerFolder {
    folder: PathBuf,
    /// Последний, кто с ней работал. Он может ещё дописывать своё.
    last: DiskSink,
    /// Когда к отметкам в ней брались в последний раз.
    tried_at: Instant,
}

impl FormerFolder {
    pub fn of(folder: PathBuf, last: DiskSink) -> Self {
        Self {
            folder,
            last,
            tried_at: Instant::now(),
        }
    }

    pub fn is_at(&self, folder: &Path) -> bool {
        self.folder == folder
    }

    pub fn watching(&self) -> Watching {
        self.last.watching()
    }

    /// Закрепили, оставили или отпустили фрагмент: отметки в папке должны стать такими же. Приёмник для этого заводят на один раз: занимать
    /// папку дольше незачем.
    pub fn pins_changed(&mut self, settings: &Settings, run: &Run) -> io::Result<()> {
        // И для попытки, которая сорвалась: следующая — через тот же срок.
        self.tried_at = Instant::now();
        let predecessor = Some(self.watching());
        let last = DiskSink::start(self.folder.clone(), settings, run.clone(), predecessor)?;
        last.ask_to_close();
        self.last = last;
        Ok(())
    }

    /// Ждёт ли здесь отметки то, что поставить её в прошлый раз не вышло.
    pub fn awaits_marks(&self) -> bool {
        !self.marks().waiting.is_empty()
    }

    /// Пора ли попробовать ещё раз.
    pub fn is_time_to_retry(&self, settings: &Settings) -> bool {
        self.awaits_marks() && self.tried_at.elapsed() >= settings.disk.retry_after
    }

    /// Когда заглянуть сюда снова. `None` — незачем: всё отмечено, и работать здесь уже некому.
    pub fn next_look(&self, settings: &Settings) -> Option<Duration> {
        let retry_after = settings.disk.retry_after;
        if self.awaits_marks() {
            return Some(retry_after.saturating_sub(self.tried_at.elapsed()));
        }
        // Приёмник ещё ставит отметки, и чем это кончится, видно будет потом.
        (!self.watching().is_over()).then_some(retry_after)
    }

    pub fn marks(&self) -> Marks {
        self.last.marks()
    }
}
