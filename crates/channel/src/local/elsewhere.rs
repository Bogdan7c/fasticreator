//! Локального канала на этой системе нет. Программа узнаёт об этом причиной, а веб-канал и stdin работают.
use super::LocalPlace;
use crate::{door::Shared, listener::OpenError};
use std::{path::Path, sync::Arc};

pub(super) const EXTENSION: &str = "sock";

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
