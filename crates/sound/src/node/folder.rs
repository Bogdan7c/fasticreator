//! Файлы узла как они есть: в таком виде он лежит в папке, в проекте и на обмене.
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};
use thiserror::Error;

/// Описание и шейдер одного узла.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeFiles {
    /// Текст `node.toml`.
    pub description: Arc<str>,
    /// Текст `node.wgsl`.
    pub shader: Arc<str>,
}

/// Не вышло прочитать папку узла.
#[derive(Debug, Error)]
#[error("cannot read {}: {reason}", path.display())]
pub struct FolderError {
    pub path: PathBuf,
    pub reason: io::Error,
}

impl NodeFiles {
    pub const DESCRIPTION: &str = "node.toml";
    pub const SHADER: &str = "node.wgsl";

    pub fn new(description: &str, shader: &str) -> Self {
        Self {
            description: description.into(),
            shader: shader.into(),
        }
    }

    /// Читает папку узла. Обращается к диску, поэтому потоку звука не годится.
    pub fn read(folder: &Path) -> Result<Self, FolderError> {
        let text = |name: &str| {
            let path = folder.join(name);
            fs::read_to_string(&path).map_err(|reason| FolderError { path, reason })
        };
        Ok(Self {
            description: text(Self::DESCRIPTION)?.into(),
            shader: text(Self::SHADER)?.into(),
        })
    }
}
