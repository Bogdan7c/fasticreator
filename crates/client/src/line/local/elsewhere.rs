//! Локального канала на этой системе у редактора нет. Вместо него — веб-канал или служба через stdin.
use crate::line::Line;
use std::{
    io::{self, ErrorKind},
    path::Path,
};

pub(super) const EXTENSION: &str = "sock";
pub(super) const WHAT: &str = "channel";
pub(super) const PERSONAL_FOLDERS: &[&str] = &[];

pub(super) fn is_live(_: &Path) -> bool {
    false
}

pub(super) fn dial(_: &Path) -> io::Result<Line> {
    Err(ErrorKind::Unsupported.into())
}
