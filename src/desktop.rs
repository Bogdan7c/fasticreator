//! Просьбы к рабочему столу: показать папку в проводнике, убрать файл в корзину.
use std::{io, path::Path, process::Command};

/// Что сделать, когда проводник папку открыл. Зовут из другого потока; не открыл — не зовут вовсе.
pub(crate) type OnShown = Box<dyn FnOnce() + Send>;

/// Как показывают папку.
pub(crate) type OpensFolder = fn(&Path, OnShown) -> io::Result<()>;

/// Убирает файл в корзину системы: оттуда человек ещё может его вернуть.
pub(crate) fn move_to_trash(file: &Path) -> io::Result<()> {
    trash::delete(file).map_err(io::Error::other)
}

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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const FILE: &str = "FASTICREATOR_UNWANTED_FILE";

    /// Тело отдельного процесса: корзину система находит по его окружению. Без имени файла это пустая проверка.
    #[test]
    fn a_process_with_its_own_trash() {
        if let Some(file) = std::env::var_os(FILE) {
            move_to_trash(Path::new(&file)).unwrap();
        }
    }

    /// Файл уходит в корзину рабочего стола, и записано, откуда он: оттуда его можно вернуть. Корзина здесь своя, в папке проверки.
    #[test]
    fn an_unwanted_file_can_be_taken_back() {
        let home = TempDir::new("trash");
        let file = home.file("Voice 1 (unfinished).wav");
        std::fs::write(&file, b"said").unwrap();
        let data = home.file("data");
        std::fs::create_dir_all(&data).unwrap();
        let done = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "desktop::tests::a_process_with_its_own_trash"])
            .env("XDG_DATA_HOME", &data)
            .env(FILE, &file)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        assert!(!file.exists());
        let trash = data.join("Trash");
        let kept = trash.join("files").join("Voice 1 (unfinished).wav");
        assert_eq!(std::fs::read(kept).unwrap(), b"said");
        let about = trash
            .join("info")
            .join("Voice 1 (unfinished).wav.trashinfo");
        let about = std::fs::read_to_string(about).unwrap();
        assert!(
            about.contains("Voice%201%20%28unfinished%29.wav"),
            "{about}"
        );
        assert!(about.contains("DeletionDate="), "{about}");
    }
}
