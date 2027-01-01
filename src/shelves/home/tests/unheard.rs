//! Полки там, где система рассказывает не всё: на сетевом диске и после потерянной новости.
use super::*;
use crate::{
    disk_news::deaf::Deaf,
    test_support::{sample_files, write_effect},
};
use std::{fs, time::Instant};

const PATIENCE: Duration = Duration::from_secs(20);
const SETTLING: Duration = Duration::from_millis(20);

fn wait(what: &str, is_done: impl Fn() -> bool) {
    let until = Instant::now() + PATIENCE;
    while !is_done() {
        assert!(Instant::now() < until, "не дождались: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn hands_of(home: &ShelvesHome, settling: Duration, quiet: Duration) -> ShelfHands {
    let pace = Pace {
        lists: settling,
        effects: settling,
        templates: settling,
        quiet,
    };
    ShelfHands::start(home, pace).unwrap()
}

/// Полки на сетевом диске: сосед кладёт вещь с другого компьютера, и новости об этом не будет никогда.
#[test]
fn shelves_on_a_network_folder_are_looked_at_without_news() {
    let folder = TempDir::new("shelves-remote");
    let _remote = Deaf::remote(folder.path());
    let home = ShelvesHome::in_folder(folder.path());
    let settling = Duration::from_millis(5);
    let _hands = hands_of(&home, settling, Duration::from_secs(3600));
    // Первые частые взгляды уже позади.
    std::thread::sleep(settling * 40);
    let other = ShelvesHome::in_folder(folder.path());
    act(&other, curve("Theirs", Easing::Hold, IfTaken::Refuse)).unwrap();
    wait("чужая плавность", || {
        home.seen().contents.curves.len() == 1
    });
    let own = folder.file("data/effects");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("Warm.cube"), CUBE).unwrap();
    wait("чужая таблица", || {
        home.seen().contents.effects.luts.all().len() == 1
    });
}

/// Тихий срок проверок, где редкий взгляд обязан случиться.
const QUIET: Duration = Duration::from_secs(4);

/// Папка эффектов, о новостях из которой система молчит, и хозяин, который на неё уже насмотрелся.
fn forgotten_effects(folder: &TempDir) -> (Deaf, ShelvesHome, ShelfHands) {
    let root = folder.file("data/effects");
    fs::create_dir_all(&root).unwrap();
    let lost = Deaf::lost(&root);
    let home = ShelvesHome::in_folder(folder.path());
    let hands = hands_of(&home, SETTLING, QUIET);
    std::thread::sleep(SETTLING * 20);
    (lost, home, hands)
}

/// Новость о новой папке эффекта потерялась, и нашёл её редкий взгляд, когда половину ещё не скопировали. За самой папкой следят с этого же мига: конец копирования
/// виден сразу, а не через ещё один тихий срок.
#[test]
fn a_folder_found_by_a_rare_look_is_followed_from_that_moment() {
    let folder = TempDir::new("shelves-found");
    let (_lost, home, _hands) = forgotten_effects(&folder);
    let flare = folder.file("data/effects/flare");
    let mut files = sample_files();
    let whole = std::mem::replace(&mut files.description, "schema = ".to_owned());
    write_effect(&flare, &files);
    let is_whole = |expected: bool| {
        let seen = home.seen().contents;
        let effects = &seen.effects.effects;
        effects.len() == 1 && effects[0].effect.is_ok() == expected
    };
    wait("половина", || is_whole(false));
    // Скорые взгляды после находки тоже позади: дальше — только новости или тихий срок.
    std::thread::sleep(SETTLING * 20);
    let written = Instant::now();
    fs::write(flare.join("effect.toml"), whole).unwrap();
    wait("эффект целиком", || is_whole(true));
    assert!(written.elapsed() < QUIET / 2, "ждали редкого взгляда");
}

/// То же о папке с таблицами: в самой папке эффектов от неё ничего не меняется, и второго взгляда она не просит.
#[test]
fn a_folder_of_tables_found_by_a_rare_look_is_followed_too() {
    let folder = TempDir::new("shelves-tables");
    let (_lost, home, _hands) = forgotten_effects(&folder);
    let pack = folder.file("data/effects/Pack");
    let tables = |expected: usize| home.seen().contents.effects.luts.all().len() == expected;
    fs::create_dir(&pack).unwrap();
    fs::write(pack.join("Warm.cube"), CUBE).unwrap();
    wait("первая таблица", || tables(1));
    std::thread::sleep(SETTLING * 20);
    let written = Instant::now();
    fs::write(pack.join("Cold.cube"), CUBE).unwrap();
    wait("вторая таблица", || tables(2));
    assert!(written.elapsed() < QUIET / 2, "ждали редкого взгляда");
}
