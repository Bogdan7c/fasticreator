//! Именованный канал, чьё имя редактор держит в файле личной папки. Прежде чем отдать связь, крейт `pipes` убеждается, что на том
//! конце — тот самый живой редактор: секрет чужому каналу не достанется.
use crate::line::{Hangup, Line, over_bytes};
use pipes::PipeEnd;
use std::{io, path::Path};

pub(super) const EXTENSION: &str = "pipe";
pub(super) const WHAT: &str = "pipe";
pub(super) const PERSONAL_FOLDERS: &[&str] = &["LOCALAPPDATA"];

pub(super) fn is_live(path: &Path) -> bool {
    pipes::is_held(path)
}

pub(super) fn dial(path: &Path) -> io::Result<Line> {
    let end = pipes::connect(path)?;
    Ok(over_bytes(end.clone(), end.clone(), Pipe(end)))
}

struct Pipe(PipeEnd);

impl Hangup for Pipe {
    fn hang_up(&self) {
        self.0.cut();
    }
}
