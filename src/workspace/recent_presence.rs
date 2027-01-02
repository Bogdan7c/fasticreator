//! Есть ли на диске недавние проекты. Меню `File` рисуется каждый кадр и диск не спрашивает: на файлы смотрит наблюдатель в своих потоках, а меню читает его память.
//!
//! Следят с запуска, а не с открытия меню: ответ готов к тому мигу, когда меню откроют, и пункты под мышью не прыгают.
use crate::file_watch::{FileWatch, Standing};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    time::Duration,
};

/// Пока наблюдателя нет, о каждом файле ничего не известно, и прятать нечего.
#[derive(Default)]
pub(super) struct RecentPresence(Option<FileWatch>);

impl RecentPresence {
    /// `ring` зовут из чужого потока, когда о каком-нибудь файле узнали новое: окну пора перерисоваться.
    pub fn start(ring: impl Fn() + Send + Sync + 'static) -> Self {
        let watch = FileWatch::start(ring);
        // Без наблюдателя меню покажет все проекты: пропавший откажет при открытии.
        let watch =
            watch.inspect_err(|error| eprintln!("Недавние проекты проверить некому: {error}"));
        Self(watch.ok())
    }

    /// Следит ровно за этими файлами. Диска здесь нет.
    pub fn follow(&self, listed: &[PathBuf], every: Duration) {
        if let Some(watch) = &self.0 {
            let paths: BTreeSet<PathBuf> = listed.iter().cloned().collect();
            watch.keep(&paths, every);
        }
    }

    /// Ответил ли диск, что такого файла нет. «Ещё не ответил» — это не «нет»: иначе проект на медленном сетевом диске выглядел бы пропавшим.
    pub fn is_gone(&self, path: &Path) -> bool {
        let standing = self.0.as_ref().and_then(|watch| watch.settled(path));
        matches!(standing, Some(Standing::Gone | Standing::NotAFile))
    }

    #[cfg(test)]
    pub fn watch(&self) -> &FileWatch {
        self.0.as_ref().expect("наблюдатель запущен")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::{fs, os::unix::fs::PermissionsExt, time::Instant};

    /// Сколько ждать ответа диска. Только для проверки: настоящая программа не ждёт его вовсе.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Не дали спросить (нет прав, отвалилась сеть) — это не «файла нет»: прячут только на твёрдое «нет».
    #[test]
    fn a_file_the_disk_refuses_to_tell_about_is_not_gone() {
        let folder = TempDir::new("recent-refused");
        let closed = folder.file("closed");
        fs::create_dir(&closed).unwrap();
        let (hidden, missing) = (closed.join("film.fcreator"), folder.file("lost.fcreator"));
        fs::write(&hidden, "film").unwrap();
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        // Администратору права не помеха: проверять нечего, и это говорят вслух.
        let is_refused = fs::metadata(&hidden).is_err();
        assert!(is_refused, "проверку запустили с правами администратора");

        let presence = RecentPresence::start(|| ());
        let listed = [hidden.clone(), missing.clone()];
        presence.follow(&listed, Duration::from_millis(20));
        let until = Instant::now() + PATIENCE;
        let answered = |path: &Path| presence.watch().settled(path).is_some();
        while !(answered(&hidden) && answered(&missing)) {
            assert!(Instant::now() < until, "диск так и не ответил");
            std::thread::sleep(Duration::from_millis(5));
        }
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();

        assert!(presence.is_gone(&missing));
        assert!(!presence.is_gone(&hidden));
    }
}
