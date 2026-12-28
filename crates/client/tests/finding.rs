//! Как программа находит открытый редактор и что бывает, когда его закрыли и открыли снова.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use channel::LocalPlace;
use client::{Client, Dial as _, Error, Local, News, Return, Settings};
use common::{caller::leave_dead, *};
use std::{fs, path::PathBuf, time::Duration};

/// Своя папка проверки; кончится вместе с ней.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("fcf-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        Self(folder)
    }

    fn place(&self, name: &str) -> LocalPlace {
        LocalPlace {
            folder: self.0.clone(),
            name: format!("{name}.{}", LocalPlace::EXTENSION),
        }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Находятся только открытые, последний открытый — первым. Папки может и не быть вовсе.
#[test]
fn only_open_editors_are_found_and_the_latest_is_first() {
    let bench = Bench::new();
    let folder = Folder::new("found");
    assert_eq!(Local::running_in(&folder.0).unwrap(), []);
    let first = bench.door.open_local(&folder.place("first")).unwrap();
    // Время файла у иных систем идёт шагами.
    std::thread::sleep(Duration::from_millis(50));
    let second = bench.door.open_local(&folder.place("second")).unwrap();
    let dead = folder.place("dead");
    leave_dead(&dead.folder.join(&dead.name));
    fs::write(folder.0.join("notes.txt"), "notes").unwrap();
    let found = Local::running_in(&folder.0).unwrap();
    assert_eq!(found, [Local::at(second.path()), Local::at(first.path())]);
    for editor in found {
        editor.dial().unwrap();
    }
    drop(second);
    let found = Local::running_in(&folder.0).unwrap();
    assert_eq!(found, [Local::at(first.path())]);
}

/// Локальный канал закрыли и открыли на том же месте: программа вернулась сама и на своё место.
#[test]
fn a_program_returns_through_a_reopened_channel() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let folder = Folder::new("reopened");
    let local = bench.door.open_local(&folder.place("editor")).unwrap();
    let helper = come_locally(&local, "helper").unwrap();
    let (id, before) = (helper.id(), bench.markers());
    drop(local);
    let _again = bench.door.open_local(&folder.place("editor")).unwrap();
    mark(&helper, "2s").unwrap();
    assert_eq!(bench.markers(), before + 1);
    assert_eq!(helper.id(), id);
    let back = helper.next_news(PATIENCE).unwrap();
    assert_eq!(back, Some(News::Back(Return::SamePlace)));
}

/// Закрыли насовсем: программа узнаёт об этом ошибкой, а не ждёт вечно. Сама программа тоже уходит сразу.
#[test]
fn a_channel_closed_for_good_ends_in_an_error() {
    let mut bench = Bench::new();
    bench.connector("helper", allow(&TO_EDIT));
    let local = bench.open_local();
    let hurried = Settings {
        reconnect_for: Duration::from_millis(200),
        ..settings("helper")
    };
    let left = come_locally(&local, "helper").unwrap();
    left.close();
    bench.wait("ушедшего отпустили", || {
        bench.door.connections().is_empty()
    });
    let dial = Local::at(local.path());
    let helper = Client::connect(dial, entrance("helper"), hurried).unwrap();
    drop(local);
    assert!(matches!(helper.situation(), Err(Error::Disconnected)));
}
