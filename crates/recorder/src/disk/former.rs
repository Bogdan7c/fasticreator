//! Папка, куда этот запуск писал раньше: запись на диск выключили, кончилось её время или выбрали другую папку. Глав туда больше не несут, но
//! сберечь или отпустить могут и то, что в ней уже лежит.
use super::{DiskSink, Run, Watching};
use crate::{fragments::FragmentId, settings::Settings};
use std::{
    io,
    path::{Path, PathBuf},
};

pub(crate) struct FormerFolder {
    folder: PathBuf,
    /// Последний, кто с ней работал. Он может ещё дописывать своё.
    last: DiskSink,
}

impl FormerFolder {
    pub fn of(folder: PathBuf, last: DiskSink) -> Self {
        Self { folder, last }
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
        let predecessor = Some(self.watching());
        let last = DiskSink::start(self.folder.clone(), settings, run.clone(), predecessor)?;
        last.ask_to_close();
        self.last = last;
        Ok(())
    }

    /// Что отметить в этой папке не вышло.
    pub fn unmarked(&self) -> Vec<FragmentId> {
        self.last.status().unmarked
    }
}
