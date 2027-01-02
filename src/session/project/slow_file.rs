//! Файл на медленном диске: проверки сами решают, когда его дочитают.
use std::{
    fs,
    io::Write as _,
    os::unix::fs::OpenOptionsExt as _,
    path::PathBuf,
    time::{Duration, Instant},
};

/// Дольше этого чтения не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

/// Файл, который не дочитать, пока не разрешат: на его месте именованный канал.
pub struct SlowFile {
    pub path: PathBuf,
    inside: Vec<u8>,
}

impl SlowFile {
    pub fn at(path: PathBuf, inside: Vec<u8>) -> Self {
        let made = std::process::Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        Self { path, inside }
    }

    /// Ждёт, пока файл начнут читать, и делает `meanwhile`. Потом даёт его дочитать. Для остальных на этом месте уже обычный файл.
    pub fn while_it_is_read(&self, meanwhile: impl FnOnce()) {
        let mut pipe = self.hold();
        self.becomes_usual();
        meanwhile();
        pipe.write_all(&self.inside).unwrap();
    }

    /// Ждёт, пока файл начнут читать. Пока ответ жив, не дочитает никто: ни тот, кто начал, ни следующие. Отпустили — всем им достаётся
    /// пустой файл.
    pub fn hold(&self) -> fs::File {
        let until = Instant::now() + PATIENCE;
        loop {
            // Читателя нет — не ждать, а сказать об этом.
            let no_wait = rustix::fs::OFlags::NONBLOCK.bits().cast_signed();
            let opened = fs::File::options()
                .write(true)
                .custom_flags(no_wait)
                .open(&self.path);
            if let Ok(pipe) = opened {
                rustix::fs::fcntl_setfl(&pipe, rustix::fs::OFlags::empty()).unwrap();
                return pipe;
            }
            assert!(Instant::now() < until, "читать так и не начали");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// На этом месте снова обычный файл, а те, кто уже читает, ждут по-прежнему.
    pub fn becomes_usual(&self) {
        let usual = self.path.with_extension("usual");
        fs::write(&usual, &self.inside).unwrap();
        fs::rename(&usual, &self.path).unwrap();
    }
}
