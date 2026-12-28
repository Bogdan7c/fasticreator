//! Локального канала на этой системе у редактора пока нет. Вместо него — веб-канал или служба через stdin.
use super::{Dial, Line};
use std::{
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local(PathBuf);

impl Local {
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn usual_folder() -> Option<PathBuf> {
        None
    }

    pub fn running_in(_: &Path) -> io::Result<Vec<Self>> {
        Err(ErrorKind::Unsupported.into())
    }

    pub fn newest() -> io::Result<Self> {
        Err(ErrorKind::Unsupported.into())
    }
}

impl Dial for Local {
    fn dial(&self) -> io::Result<Line> {
        Err(ErrorKind::Unsupported.into())
    }
}
