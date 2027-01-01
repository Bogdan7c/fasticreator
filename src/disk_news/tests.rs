//! Новости с настоящего диска: о своём говорят, о чужом молчат, а папка может появиться позже или смениться другой.
use super::*;
use crate::test_support::TempDir;
use std::{
    sync::mpsc::{Receiver, channel},
    time::Duration,
};

/// Дольше этого новостей не ждут: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(20);
/// Столько ждут, чтобы убедиться, что новости нет.
const SILENCE: Duration = Duration::from_millis(200);

struct Bench {
    news: DiskNews,
    rung: Receiver<()>,
}

impl Bench {
    fn new() -> Self {
        let (ring, rung) = channel();
        let news = DiskNews::start(move || {
            let _ = ring.send(());
        });
        Self { news, rung }
    }

    fn keep_folder(&mut self, folder: &Path) {
        let mut places = Places::default();
        places.add_folder(folder);
        assert_eq!(self.news.keep(places), Heard::Everything);
    }

    fn keep_file(&mut self, file: &Path) {
        let mut places = Places::default();
        places.add_file(file);
        assert_eq!(self.news.keep(places), Heard::Everything);
    }

    fn hears(&self, what: &str) {
        self.rung.recv_timeout(PATIENCE).expect(what);
        // Одно дело даёт несколько событий: следующему о них знать незачем.
        while self.rung.recv_timeout(SILENCE).is_ok() {}
    }

    fn is_silent(&self, what: &str) {
        assert!(self.rung.recv_timeout(SILENCE).is_err(), "{what}");
    }
}

#[test]
fn a_file_is_heard_of_and_its_neighbour_is_not() {
    let folder = TempDir::new("news-file");
    let own = folder.file("own.toml");
    let mut bench = Bench::new();
    bench.keep_file(&own);
    fs::write(folder.file("other.toml"), "1").unwrap();
    bench.is_silent("чужой файл");
    fs::write(&own, "1").unwrap();
    bench.hears("свой появился");
    assert_eq!(fs::read(&own).unwrap(), b"1");
    bench.is_silent("чтение — не новость");
    // Так пишут редакторы: рядом и на место прежнего.
    for round in 0..3 {
        let draft = folder.file("draft");
        fs::write(&draft, round.to_string()).unwrap();
        fs::rename(&draft, &own).unwrap();
        bench.hears("подменили целиком");
    }
    fs::remove_file(&own).unwrap();
    bench.hears("свой убрали");
}

#[test]
fn a_folder_may_come_later() {
    let folder = TempDir::new("news-later");
    let own = folder.file("data/fonts");
    let mut bench = Bench::new();
    bench.keep_folder(&own);
    fs::create_dir(folder.file("data")).unwrap();
    bench.hears("папка по дороге");
    bench.keep_folder(&own);
    fs::create_dir(&own).unwrap();
    bench.hears("сама папка");
    bench.keep_folder(&own);
    fs::write(own.join("font.ttf"), "1").unwrap();
    bench.hears("файл в ней");
}

/// Папку сменили другой под тем же именем: новости прежней больше ни к чему, а новая обязана их давать.
#[test]
fn another_folder_under_the_same_name_is_followed() {
    let folder = TempDir::new("news-swapped");
    let own = folder.file("effects");
    fs::create_dir(&own).unwrap();
    let mut bench = Bench::new();
    bench.keep_folder(&own);
    fs::rename(&own, folder.file("old")).unwrap();
    bench.hears("папку унесли");
    fs::create_dir(&own).unwrap();
    bench.keep_folder(&own);
    while bench.rung.recv_timeout(SILENCE).is_ok() {}
    fs::write(own.join("one.cube"), "1").unwrap();
    bench.hears("файл в новой");
    fs::write(folder.file("old").join("two.cube"), "1").unwrap();
    bench.is_silent("прежняя больше не наша");
}

#[cfg(unix)]
#[test]
fn a_file_behind_a_link_is_heard_of() {
    let folder = TempDir::new("news-link");
    let (kept, own) = (folder.file("dotfiles"), folder.file("home"));
    for folder in [&kept, &own] {
        fs::create_dir(folder).unwrap();
    }
    fs::write(kept.join("settings.toml"), "1").unwrap();
    let link = own.join("settings.toml");
    std::os::unix::fs::symlink(kept.join("settings.toml"), &link).unwrap();
    let mut bench = Bench::new();
    bench.keep_file(&link);
    fs::write(kept.join("settings.toml"), "2").unwrap();
    bench.hears("правка файла за ссылкой");
}

#[test]
fn only_what_is_followed_is_news() {
    let mut places = Places::default();
    places.add_file(Path::new("/a/b/own.toml"));
    places.add_folder(Path::new("/a/shelf/fonts"));
    for ours in [
        "/a",
        "/a/b",
        "/a/b/own.toml",
        "/a/shelf",
        "/a/shelf/fonts",
        "/a/shelf/fonts/x.ttf",
    ] {
        assert!(places.is_about(Path::new(ours)), "{ours}");
    }
    for others in [
        "/a/b/own.toml.lock",
        "/a/bb",
        "/a/shelf/fonts2",
        "/a/shelf/fonts/deep/x.ttf",
        "/b",
    ] {
        assert!(!places.is_about(Path::new(others)), "{others}");
    }
}
