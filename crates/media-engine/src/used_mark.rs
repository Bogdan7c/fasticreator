//! Отметка о том, что готовой работой пользовались. Уборка кеша первым выбрасывает давно забытое, а
//! пользовались ли файлом, видно только по его времени.
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime},
};

/// Свежее этого отмечать незачем: уборка считает днями.
const FRESH: Duration = Duration::from_secs(60 * 60);

/// Ставит файлу нынешнее время. Сбой работе не мешает: файл просто раньше сочтут забытым.
pub fn mark_as_used(path: &Path) {
    let mark = || {
        let used = fs::metadata(path)?.modified()?;
        // Часы могли перевести назад: время из будущего трогать не нужно.
        if used.elapsed().is_ok_and(|age| age > FRESH) {
            fs::File::options()
                .append(true)
                .open(path)?
                .set_modified(SystemTime::now())?;
        }
        std::io::Result::Ok(())
    };
    if let Err(error) = mark() {
        eprintln!("{} не отмечен нужным: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn only_forgotten_files_get_a_new_time() {
        let path = std::env::temp_dir().join(format!("fasticreator-used-{}", std::process::id()));
        fs::write(&path, "x").unwrap();
        let age = |seconds| {
            let time = SystemTime::now() - Duration::from_secs(seconds);
            fs::File::options()
                .append(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
            mark_as_used(&path);
            fs::metadata(&path)
                .unwrap()
                .modified()
                .unwrap()
                .elapsed()
                .unwrap()
                .as_secs()
        };
        assert!(age(100) >= 100, "и так свежий");
        assert!(age(90_000) < 60);
        fs::remove_file(&path).unwrap();
        // Файла уже нет: это не повод падать.
        mark_as_used(&path);
    }
}
