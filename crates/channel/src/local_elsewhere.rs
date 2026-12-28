//! Локального канала на этой системе пока нет: в Windows ему нужен именованный канал с правами только владельцу, а
//! стандартная библиотека их не умеет. Программа узнаёт об этом причиной, а веб-канал и stdin работают.
use crate::{door::Shared, listener::OpenError};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalPlace {
    pub folder: PathBuf,
    pub name: String,
}

/// Открытым такой канал здесь не бывает.
pub struct LocalDoor(std::convert::Infallible);

impl LocalDoor {
    pub fn path(&self) -> &Path {
        match self.0 {}
    }
}

pub(crate) fn open(_: &Arc<Shared>, _: &LocalPlace) -> Result<LocalDoor, OpenError> {
    Err(OpenError::NoSuchChannel)
}
