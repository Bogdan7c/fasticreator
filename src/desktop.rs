//! Просьбы к рабочему столу: показать папку в проводнике.
use std::{io, path::Path, process::Command};

/// Что сделать, когда проводник папку открыл. Зовут из другого потока; не открыл — не зовут вовсе.
pub(crate) type OnShown = Box<dyn FnOnce() + Send>;

/// Как показывают папку.
pub(crate) type OpensFolder = fn(&Path, OnShown) -> io::Result<()>;

/// Открывает папку в программе, которую выбрал человек. Нет папки — создаёт.
pub(crate) fn open_folder(folder: &Path, on_shown: OnShown) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut opener = Command::new("xdg-open").arg(folder).spawn()?;
    std::thread::Builder::new()
        .name("open-folder".into())
        .spawn(move || match opener.wait() {
            Ok(status) if status.success() => on_shown(),
            Ok(status) => eprintln!("desktop: папка не открылась: {status}"),
            Err(error) => eprintln!("desktop: папка не открылась: {error}"),
        })?;
    Ok(())
}
