//! Просьбы к рабочему столу: показать папку в проводнике, убрать файл в корзину.
use std::{
    io,
    path::Path,
    process::{Command, ExitStatus},
};

/// Чем кончилась просьба показать папку.
#[derive(Debug)]
pub(crate) enum FolderAnswer {
    /// Проводник открыл папку.
    Shown,
    /// До проводника не дошло: папку не завести или такой программы нет.
    NotStarted(io::Error),
    /// Проводник запустился и сказал, что не вышло.
    Refused(ExitStatus),
}

/// Кому ответить. Зовут из другого потока, ровно один раз.
pub(crate) type OnAnswer = Box<dyn FnOnce(FolderAnswer) + Send>;

/// Как показывают папку. Ошибка — просьбу не приняли, и ответа не будет.
pub(crate) type OpensFolder = fn(&Path, OnAnswer) -> io::Result<()>;

/// Убирает файл в корзину системы: оттуда человек ещё может его вернуть.
pub(crate) fn move_to_trash(file: &Path) -> io::Result<()> {
    trash::delete(file).map_err(io::Error::other)
}

/// Открывает папку в программе, которую выбрал человек. Нет папки — создаёт.
///
/// Всё это идёт в своём потоке: зовут из-под кадра окна, а диск с папкой может и молчать.
pub(crate) fn open_folder(folder: &Path, on_answer: OnAnswer) -> io::Result<()> {
    let folder = folder.to_owned();
    std::thread::Builder::new()
        .name("open-folder".into())
        .spawn(move || on_answer(show(&folder)))?;
    Ok(())
}

/// Заводит папку, зовёт проводник и ждёт, что он скажет.
fn show(folder: &Path) -> FolderAnswer {
    let ended = std::fs::create_dir_all(folder)
        .and_then(|()| Command::new("xdg-open").arg(folder).spawn())
        .and_then(|mut opener| opener.wait());
    match ended {
        Ok(status) if status.success() => FolderAnswer::Shown,
        Ok(status) => FolderAnswer::Refused(status),
        Err(error) => FolderAnswer::NotStarted(error),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::{
        fs::Permissions, os::unix::fs::PermissionsExt, path::PathBuf, sync::mpsc::channel,
        time::Duration,
    };

    const FILE: &str = "FASTICREATOR_UNWANTED_FILE";
    const OPENING: &str = "FASTICREATOR_OPENING_CHECK";

    /// Вместо проводника: записывает, что ему назвали, и ждёт, пока разрешат закончить. Ждёт не вечно: упавшая проверка не должна оставить его жить.
    const FAKE_OPENER: &str = r#"#!/bin/sh
case "$1" in */refused) exit 3 ;; esac
printf '%s' "$1" > "$FASTICREATOR_OPENING_CHECK/asked"
left=3000
while [ ! -e "$FASTICREATOR_OPENING_CHECK/gate" ] && [ "$left" -gt 0 ]; do
    left=$((left - 1))
    /usr/bin/sleep 0.01
done
"#;

    /// Тело отдельного процесса: проводника ищут по его `PATH`, а там только подставной. Без переменной это пустая проверка. Подставной пишется здесь, а
    /// не в общем наборе: запускать файл, пока соседняя проверка того же процесса заводит свой, нельзя.
    #[test]
    fn a_process_with_its_own_opener() {
        let Some(home) = std::env::var_os(OPENING) else {
            return;
        };
        let home = PathBuf::from(home);
        let opener = home.join("xdg-open");
        std::fs::write(&opener, FAKE_OPENER).unwrap();
        std::fs::set_permissions(&opener, Permissions::from_mode(0o755)).unwrap();
        let (send, answers) = channel();
        let ask = |folder: &Path| {
            let send = send.clone();
            let on_answer = Box::new(move |answer| {
                send.send((answer, std::thread::current().id())).unwrap();
            });
            open_folder(folder, on_answer).unwrap();
        };
        let wait = || {
            answers
                .recv_timeout(Duration::from_secs(60))
                .expect("ответ")
        };

        // Проводник ещё открывает (ждёт разрешения), а просьба уже вернулась: под кадром его не ждут.
        let new = home.join("new");
        ask(&new);
        assert!(answers.try_recv().is_err());
        std::fs::write(home.join("gate"), b"").unwrap();
        let (answer, answered_on) = wait();
        assert!(matches!(answer, FolderAnswer::Shown), "{answer:?}");
        assert_ne!(answered_on, std::thread::current().id());
        assert!(new.is_dir());
        assert_eq!(
            std::fs::read_to_string(home.join("asked")).unwrap(),
            new.to_str().unwrap()
        );

        ask(&home.join("refused"));
        let (answer, _) = wait();
        assert!(matches!(answer, FolderAnswer::Refused(_)), "{answer:?}");

        // Папку не завести: об этом говорит ответ, а не сама просьба, — значит, и на диск она не ходила.
        std::fs::write(home.join("file"), b"").unwrap();
        ask(&home.join("file").join("inside"));
        let (answer, _) = wait();
        assert!(matches!(answer, FolderAnswer::NotStarted(_)), "{answer:?}");
    }

    /// Просьба возвращается сразу, а папку заводит и проводника ждёт свой поток.
    #[test]
    fn a_folder_is_made_and_shown_aside() {
        let home = TempDir::new("opener");
        let mut process = Command::new(std::env::current_exe().unwrap());
        let done = engine::test_program::lives_in(&mut process, home.path())
            .args(["--exact", "desktop::tests::a_process_with_its_own_opener"])
            .env(OPENING, home.path())
            .env("PATH", home.path())
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        // Имя тела проверки могли переименовать, и отдельный процесс не проверил бы ничего.
        assert!(home.file("asked").exists(), "{done:?}");
    }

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
        let mut process = Command::new(std::env::current_exe().unwrap());
        let done = engine::test_program::lives_in(&mut process, home.path())
            .args(["--exact", "desktop::tests::a_process_with_its_own_trash"])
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
