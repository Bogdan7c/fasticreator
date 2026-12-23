//! Просьбы к рабочему столу: показать папку в проводнике.
use std::{io, path::Path, process::Command};

/// Открывает папку в программе, которую выбрал человек. Нет папки — создаёт.
pub(crate) fn open_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let mut opener = Command::new("xdg-open").arg(folder).spawn()?;
    std::thread::Builder::new()
        .name("open-folder".into())
        .spawn(move || match opener.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => eprintln!("desktop: папка не открылась: {status}"),
            Err(error) => eprintln!("desktop: папка не открылась: {error}"),
        })?;
    Ok(())
}
