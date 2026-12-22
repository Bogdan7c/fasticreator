//! Папка с моделями: что уже есть и что с этим можно сделать.
use crate::{
    catalogue::{Model, RemoteFile},
    download::Download,
    error::{Result, StoreError},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Что из модели лежит на диске.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    Absent,
    /// Скачивание прервалось; продолжится с этого места.
    Partial {
        bytes: u64,
    },
    Ready,
}

/// Папка с моделями. У каждой модели своя вложенная.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

impl Store {
    pub const fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Где лежит модель. Пользоваться файлами можно, когда она [`Presence::Ready`].
    pub fn folder(&self, model: &Model) -> PathBuf {
        self.root.join(&model.id)
    }

    /// Файл получает своё имя только после сверки суммы, поэтому здесь хватает его размера.
    pub fn presence(&self, model: &Model) -> Presence {
        let folder = self.folder(model);
        let bytes = model.files.iter().map(|file| done(&folder, file)).sum();
        if model.files.iter().all(|file| is_ready(&folder, file)) {
            Presence::Ready
        } else if bytes > 0 {
            Presence::Partial { bytes }
        } else {
            Presence::Absent
        }
    }

    /// Начинает или продолжает скачивание на отдельном потоке. `on_change` зовётся с него, когда
    /// есть что показать.
    pub fn download(
        &self,
        model: &Model,
        on_change: impl Fn() + Send + 'static,
    ) -> Result<Download> {
        Download::start(self.folder(model), model.clone(), on_change)
    }

    /// Удаляет файлы модели, вместе с недокачанными. Чужое в этой папке не трогает.
    pub fn remove(&self, model: &Model) -> Result<()> {
        let folder = self.folder(model);
        for file in &model.files {
            for path in [folder.join(&file.name), partial(&folder, file)] {
                match fs::remove_file(&path) {
                    Err(source) if source.kind() != io::ErrorKind::NotFound => {
                        return Err(StoreError::Disk { path, source });
                    }
                    _ => {}
                }
            }
        }
        match fs::remove_dir(&folder) {
            Err(source)
                if !matches!(
                    source.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                ) =>
            {
                Err(StoreError::Disk {
                    path: folder,
                    source,
                })
            }
            _ => Ok(()),
        }
    }
}

/// Имя недокачанного файла.
pub(crate) fn partial(folder: &Path, file: &RemoteFile) -> PathBuf {
    folder.join(format!("{}.part", file.name))
}

fn size(path: &Path) -> Option<u64> {
    fs::metadata(path).ok().map(|metadata| metadata.len())
}

pub(crate) fn is_ready(folder: &Path, file: &RemoteFile) -> bool {
    size(&folder.join(&file.name)) == Some(file.bytes)
}

/// Сколько байт файла уже на диске.
pub(crate) fn done(folder: &Path, file: &RemoteFile) -> u64 {
    if is_ready(folder, file) {
        return file.bytes;
    }
    size(&partial(folder, file)).unwrap_or(0).min(file.bytes)
}
