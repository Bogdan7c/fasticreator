//! Хозяин полок на настоящем диске, без окна и без ядра: что ложится в файлы, что в них остаётся чужого и чем просьба кончается.
mod damaged;
mod foreign_hands;
mod nobody_waits;
mod unheard;

use super::*;
use crate::{
    model::keyframe::{Easing, Spring},
    personal_file::IfTaken,
    shelves::{
        from_document::Content,
        order::{Also, Deed, Exported, WrongFile, named},
    },
    test_support::{TempDir, sample_files, write_effect},
};
use document::file_lock::FileLock;
use std::{fs, path::PathBuf, time::Duration};

const CUBE: &str = "LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";

fn curve(name: &str, easing: Easing, if_taken: IfTaken) -> Deed {
    Deed::Put {
        item: named(name),
        content: Box::new(Content::Curve(easing)),
        if_taken,
    }
}

fn spring(bounce: f32) -> Easing {
    Easing::Spring(Spring::new(bounce).unwrap())
}

fn remove(shelf: ShelfName, name: &str) -> Deed {
    let item = named(name);
    Deed::Remove { shelf, item }
}

fn import(shelf: ShelfName, from: PathBuf, if_taken: IfTaken) -> Deed {
    Deed::Import {
        shelf,
        from,
        if_taken,
    }
}

fn act(home: &ShelvesHome, order: impl Into<Order>) -> Result<Done, NotDone> {
    home.carry_out_for_client(order.into(), Cause::kernel())
}

fn curves(home: &ShelvesHome) -> Vec<(String, Easing)> {
    let seen = home.shown(ShelfName::Curves);
    let all = seen.contents.curves.iter();
    all.map(|own| (own.name.clone(), own.easing)).collect()
}

fn curve_file(folder: &TempDir) -> PathBuf {
    let config = folder.file("config");
    fs::create_dir_all(&config).unwrap();
    config.join("curves.json")
}

fn text_of(file: &Path) -> String {
    fs::read_to_string(file).unwrap()
}

/// Два редактора на одной полке: каждый кладёт своё, не зная о чужом, и целы оба.
#[test]
fn two_programs_do_not_lose_each_others_work() {
    let folder = TempDir::new("shelves-two");
    let homes = [
        ShelvesHome::in_folder(folder.path()),
        ShelvesHome::in_folder(folder.path()),
    ];
    std::thread::scope(|scope| {
        for (own, home) in homes.iter().enumerate() {
            scope.spawn(move || {
                for number in 0..40 {
                    let name = format!("{own}-{number:02}");
                    act(home, curve(&name, Easing::Hold, IfTaken::Refuse)).unwrap();
                }
            });
        }
    });
    let again = ShelvesHome::in_folder(folder.path());
    assert_eq!(curves(&again).len(), 80);
    for home in &homes {
        home.look_now();
        assert_eq!(curves(home).len(), 80, "чужое видно и без перезапуска");
    }
}

/// Занятое имя: отказ, замена или номер — как велели. То же самое содержимое спором не считается.
#[test]
fn a_taken_name_is_settled_the_way_it_was_asked() {
    let folder = TempDir::new("shelves-taken");
    let home = ShelvesHome::in_folder(folder.path());
    let first = act(&home, curve(" Snappy ", spring(0.2), IfTaken::Refuse)).unwrap();
    assert_eq!(
        (first.item, first.is_changed),
        (Some(named("Snappy")), true)
    );

    let again = act(&home, curve("Snappy", spring(0.2), IfTaken::Refuse)).unwrap();
    assert_eq!((again.version, again.is_changed), (first.version, false));

    let refused = act(&home, curve("Snappy", spring(0.4), IfTaken::Refuse));
    assert_eq!(refused, Err(NotDone::Taken(named("Snappy"))));
    assert_eq!(curves(&home), [("Snappy".to_owned(), spring(0.2))]);

    let beside = act(&home, curve("Snappy", spring(0.4), IfTaken::AddNumber)).unwrap();
    assert_eq!(beside.item, Some(named("Snappy 2")));
    act(&home, curve("Snappy", spring(0.6), IfTaken::Replace)).unwrap();
    let all = [("Snappy", spring(0.6)), ("Snappy 2", spring(0.4))];
    assert_eq!(curves(&home), all.map(|(name, own)| (name.to_owned(), own)));

    let onto = Deed::Rename {
        shelf: ShelfName::Curves,
        item: named("Snappy 2"),
        to: "Snappy".to_owned(),
        if_taken: IfTaken::Refuse,
    };
    assert_eq!(act(&home, onto), Err(NotDone::Taken(named("Snappy"))));
    for bad in ["", "  ", "two\nlines"] {
        let refused = act(&home, curve(bad, Easing::Hold, IfTaken::Refuse));
        assert_eq!(refused, Err(NotDone::BadName));
    }
}

/// Правят и убирают то, что видели. Сменили вещь с тех пор — она остаётся чужой; перемена соседней вещи не мешает.
#[test]
fn a_thing_changed_meanwhile_is_left_alone() {
    let folder = TempDir::new("shelves-expected");
    let [home, other] = [(); 2].map(|()| ShelvesHome::in_folder(folder.path()));
    act(&home, curve("A", spring(0.1), IfTaken::Refuse)).unwrap();
    let seen = act(&home, curve("B", spring(0.1), IfTaken::Refuse)).unwrap();
    // Сосед меняет A, а здесь об этом ещё не знают.
    act(&other, curve("A", spring(0.5), IfTaken::Replace)).unwrap();
    let expecting = |deed| Order {
        deed,
        expected: Some(seen.version),
    };
    let stale = act(&home, expecting(remove(ShelfName::Curves, "A")));
    assert!(
        matches!(&stale, Err(NotDone::MovedOn { item, .. }) if item.name == "A"),
        "{stale:?}"
    );
    assert_eq!(curves(&home)[0], ("A".to_owned(), spring(0.5)));
    act(&home, expecting(remove(ShelfName::Curves, "B"))).unwrap();
    // Версию из прошлого запуска помнить не о чем: счёт начат заново.
    let restarted = ShelvesHome::in_folder(folder.path());
    let old = Order {
        deed: remove(ShelfName::Curves, "A"),
        expected: Some(9_000),
    };
    assert!(matches!(act(&restarted, old), Err(NotDone::MovedOn { .. })));
}

/// Файл, которого не понять, не трогают: ни записью, ни «пустой полкой». Человеку говорят один раз.
#[test]
fn a_damaged_file_is_left_exactly_as_it_is() {
    let folder = TempDir::new("shelves-damaged");
    let file = curve_file(&folder);
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, curve("Mine", spring(0.3), IfTaken::Refuse)).unwrap();
    let broken = [
        r#"{ "curves": [ { "name": "Mine", "easing""#,
        r#"{ "curves": "none" }"#,
        r#"{ "curves": [ { "name": "Mine", "easing": { "unheard_of": 7 } } ] }"#,
    ];
    for text in broken {
        fs::write(&file, text).unwrap();
        home.look_now();
        for deed in [
            curve("Other", Easing::Hold, IfTaken::Replace),
            remove(ShelfName::Curves, "Mine"),
        ] {
            let refused = act(&home, deed);
            assert!(
                matches!(refused, Err(NotDone::Damaged { .. })),
                "{refused:?}"
            );
        }
        assert_eq!(text_of(&file), text);
        assert_eq!(curves(&home).len(), 1, "прежнее ещё видно");
        assert!(home.seen().troubles.contains_key(&ShelfName::Curves));
        assert_eq!(home.take_complaints().len(), 1, "{text}");
        assert!(home.take_complaints().is_empty());
        // Человек починил — полка снова работает.
        fs::write(
            &file,
            r#"{ "curves": [ { "name": "Mine", "easing": "hold" } ] }"#,
        )
        .unwrap();
        home.look_now();
        assert!(home.seen().troubles.is_empty());
    }
    let new = ShelvesHome::in_folder(folder.path());
    fs::write(&file, broken[0]).unwrap();
    assert!(curves(&new).is_empty());
    assert!(!new.seen().troubles.is_empty(), "полка не пуста, а сломана");
}

/// То, что лежало на полке до запуска, — не перемена: рассказывать о нём некому и незачем.
#[test]
fn what_was_there_before_is_not_a_change() {
    let folder = TempDir::new("shelves-first-look");
    let before = ShelvesHome::in_folder(folder.path());
    act(&before, curve("Old", Easing::Hold, IfTaken::Refuse)).unwrap();
    let home = ShelvesHome::in_folder(folder.path());
    let version = home.seen().version;
    home.look_now();
    assert_eq!(curves(&home).len(), 1);
    assert_eq!(home.seen().version, version);
}

/// Своя запись не приходит второй раз как чужая перемена, а чужая приходит.
#[test]
fn own_changes_are_not_taken_for_foreign_ones() {
    let folder = TempDir::new("shelves-own-echo");
    let home = ShelvesHome::in_folder(folder.path());
    home.look_now();
    let mut version = home.seen().version;
    let source = TempDir::new("shelves-own-echo-source");
    fs::write(source.file("Warm.cube"), CUBE).unwrap();
    write_effect(&source.file("flare"), &sample_files());
    let font = include_bytes!("../../theme/fonts/JetBrainsMono-Regular.ttf");
    fs::write(source.file("mono.ttf"), font).unwrap();
    for deed in [
        curve("Mine", spring(0.3), IfTaken::Refuse),
        import(ShelfName::Luts, source.file("Warm.cube"), IfTaken::Refuse),
        import(ShelfName::Effects, source.file("flare"), IfTaken::Refuse),
        import(ShelfName::Fonts, source.file("mono.ttf"), IfTaken::Refuse),
    ] {
        let done = act(&home, deed.clone()).unwrap();
        assert!(done.is_changed && done.version > version, "{deed:?}");
        version = done.version;
        home.look_now();
        assert_eq!(home.seen().version, version, "эхо своей записи: {deed:?}");
        let again = act(&home, deed.clone()).unwrap();
        assert_eq!((again.version, again.is_changed), (version, false));
    }
    let text = text_of(&curve_file(&folder)).replace("Mine", "Theirs");
    fs::write(curve_file(&folder), text).unwrap();
    home.look_now();
    assert!(home.seen().version > version);
    assert_eq!(curves(&home)[0].0, "Theirs");
}

/// В папках чужого не заменяют, даже когда велят: там лежит не только то, что знает программа.
#[test]
fn folders_never_overwrite_what_lies_in_them() {
    let folder = TempDir::new("shelves-folders");
    let home = ShelvesHome::in_folder(folder.path());
    let source = TempDir::new("shelves-folders-source");
    let [warm, flare, mono] = ["Warm.cube", "flare", "mono.ttf"].map(|name| source.file(name));
    let fonts: [&[u8]; 2] = [
        include_bytes!("../../theme/fonts/JetBrainsMono-Regular.ttf"),
        lettering::DEFAULT_FONT,
    ];
    let mut files = sample_files();
    fs::write(&warm, CUBE).unwrap();
    write_effect(&flare, &files);
    fs::write(&mono, fonts[0]).unwrap();
    let shelves = [
        (ShelfName::Luts, &warm),
        (ShelfName::Effects, &flare),
        (ShelfName::Fonts, &mono),
    ];
    for (shelf, from) in shelves {
        act(&home, import(shelf, from.clone(), IfTaken::Refuse)).unwrap();
    }
    // Под теми же именами — уже другое.
    fs::write(&warm, CUBE.replacen("0 0 0", "0.1 0 0", 1)).unwrap();
    files.description = files.description.replacen("Anamorphic flare", "Other", 1);
    write_effect(&flare, &files);
    fs::write(&mono, fonts[1]).unwrap();
    for (shelf, from) in shelves {
        for choice in [IfTaken::Refuse, IfTaken::Replace] {
            let refused = act(&home, import(shelf, from.clone(), choice));
            assert!(
                matches!(refused, Err(NotDone::Taken(_))),
                "{shelf:?}: {refused:?}"
            );
        }
        let beside = act(&home, import(shelf, from.clone(), IfTaken::AddNumber)).unwrap();
        assert!(beside.is_changed);
    }
    let own = folder.file("data");
    assert_eq!(text_of(&own.join("effects/Warm.cube")), CUBE);
    assert_eq!(fs::read(own.join("fonts/mono.ttf")).unwrap(), fonts[0]);
    let seen = home.seen().contents;
    let effects: Vec<_> = seen.effects.effects.iter().map(|own| &own.folder).collect();
    assert_eq!(effects.len(), 2, "{effects:?}");
    // Негодное на полку не ложится.
    let notes = source.file("notes.ttf");
    fs::write(&notes, b"plain").unwrap();
    let refused = act(&home, import(ShelfName::Fonts, notes, IfTaken::Refuse));
    let is_told = |refused: &NotDone| {
        let why = WrongFile::NotAFont;
        matches!(refused, NotDone::WrongFile { why: told, .. } if *told == why)
    };
    assert!(is_told(&refused.unwrap_err()));
    // Огромный файл в память не читают: место на диске он здесь не занимает, а размер у него настоящий.
    let film = source.file("film.ttf");
    let huge = fs::File::create(&film).unwrap();
    huge.set_len(1 << 40).unwrap();
    let refused = act(&home, import(ShelfName::Fonts, film, IfTaken::Refuse));
    assert!(
        matches!(&refused, Err(NotDone::WrongFile { why: WrongFile::Unreadable(why), .. }) if why.contains("large")),
        "{refused:?}"
    );
}

/// Копия наружу ложится рядом с тем, что там уже есть.
#[test]
fn an_exported_copy_harms_nothing() {
    let folder = TempDir::new("shelves-export");
    let home = ShelvesHome::in_folder(folder.path());
    let source = TempDir::new("shelves-export-source");
    fs::write(source.file("Warm.cube"), CUBE).unwrap();
    let from = source.file("Warm.cube");
    act(&home, import(ShelfName::Luts, from, IfTaken::Refuse)).unwrap();
    let into = source.file("out");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("Warm.cube"), "mine").unwrap();
    let export = Deed::Export {
        what: Exported::Item {
            shelf: ShelfName::Luts,
            item: named("Warm.cube"),
        },
        into: into.clone(),
    };
    let done = act(&home, export).unwrap();
    assert_eq!(done.also, Also::Place(into.join("Warm 2.cube")));
    assert_eq!(text_of(&into.join("Warm.cube")), "mine");
    assert_eq!(text_of(&into.join("Warm 2.cube")), CUBE);
}

/// Не записалось — на полке прежнее, и просившему отказали: память не обещает того, чего нет на диске.
#[cfg(unix)]
#[test]
fn what_did_not_reach_the_disk_is_not_on_the_shelf() {
    let folder = TempDir::new("shelves-unwritten");
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, curve("Kept", spring(0.3), IfTaken::Refuse)).unwrap();
    let version = home.seen().version;
    // Ссылка в никуда: диск с настройками не подключён. Файлом её не подменяют.
    let file = curve_file(&folder);
    fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(folder.file("away/curves.json"), &file).unwrap();
    let refused = act(&home, curve("Lost", spring(0.4), IfTaken::Refuse));
    assert!(
        matches!(refused, Err(NotDone::NotWritten { .. })),
        "{refused:?}"
    );
    home.look_now();
    assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(curves(&home), [("Kept".to_owned(), spring(0.3))]);
    assert_eq!(home.seen().version, version);
}

/// Конец работы: просьбу окна доделывают, даже если её застали посреди дела, чужим отвечают отказом.
#[test]
fn the_last_orders_are_carried_out_and_strangers_are_refused() {
    let folder = TempDir::new("shelves-ending");
    let home = ShelvesHome::in_folder(folder.path());
    act(&home, curve("First", Easing::Hold, IfTaken::Refuse)).unwrap();
    // Соседняя программа как раз пишет этот файл.
    let theirs = FileLock::take(&curve_file(&folder)).unwrap();
    home.ask_as_owner(Cause::kernel(), curve("Last", spring(0.4), IfTaken::Refuse));
    home.stop_accepting();
    let refused = act(&home, curve("Late", Easing::Hold, IfTaken::Refuse));
    assert_eq!(refused, Err(NotDone::Ending));
    let releasing = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        drop(theirs);
    });
    assert!(home.finish(&|| false));
    releasing.join().unwrap();
    let names = |home: &ShelvesHome| -> Vec<String> {
        curves(home).into_iter().map(|(name, _)| name).collect()
    };
    let restarted = ShelvesHome::in_folder(folder.path());
    assert_eq!(names(&restarted), ["First", "Last"]);
    // Окно осталось — чужим снова можно.
    home.accept_again();
    act(&home, curve("Late", Easing::Hold, IfTaken::Refuse)).unwrap();
}

/// Диск, который не отвечает, программу не держит, и о потере сказано вслух.
#[test]
fn a_silent_disk_does_not_keep_the_program() {
    let folder = TempDir::new("shelves-silent");
    let home = ShelvesHome::in_folder(folder.path());
    curves(&home);
    let _theirs = FileLock::take(&curve_file(&folder)).unwrap();
    home.ask_as_owner(
        Cause::kernel(),
        curve("Last", Easing::Hold, IfTaken::Refuse),
    );
    let began = std::time::Instant::now();
    assert!(!home.finish(&|| true));
    assert!(began.elapsed() < Duration::from_secs(10));
    assert!(!curve_file(&folder).exists());
}

/// Руки хозяина исполняют просьбы окна без его кадров, замечают чужое сами и уходят, когда их отпустили.
#[test]
fn the_hands_work_without_a_window() {
    let folder = TempDir::new("shelves-hands");
    let home = ShelvesHome::in_folder(folder.path());
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    home.followed_by({
        let calls = Arc::clone(&calls);
        move |_| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    });
    let every = Duration::from_millis(5);
    let pace = Pace {
        lists: every,
        effects: every,
        templates: every,
        // Проверка его не дождётся: чужое замечают по новостям диска.
        quiet: Duration::from_secs(3600),
    };
    let hands = ShelfHands::start(&home, pace).unwrap();
    let wait = |what: &str, is_done: &dyn Fn() -> bool| {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !is_done() {
            assert!(std::time::Instant::now() < deadline, "не дождались: {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let ticket = home.ask_as_owner(
        Cause::kernel(),
        curve("Mine", Easing::Hold, IfTaken::Refuse),
    );
    let answer = std::cell::RefCell::new(None);
    wait("ответ", &|| {
        *answer.borrow_mut() = home.take_answer();
        answer.borrow().is_some()
    });
    let (answered, done) = answer.take().unwrap();
    assert_eq!((answered, done.unwrap().is_changed), (ticket, true));
    assert!(calls.load(std::sync::atomic::Ordering::Relaxed) > 0);
    let other = ShelvesHome::in_folder(folder.path());
    act(&other, curve("Theirs", Easing::Hold, IfTaken::Refuse)).unwrap();
    wait("чужая плавность", &|| {
        home.seen().contents.curves.len() == 2
    });
    let own = folder.file("data/effects");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("Warm.cube"), CUBE).unwrap();
    wait("чужая таблица", &|| {
        home.seen().contents.effects.luts.all().len() == 1
    });
    drop(hands);
    wait("руки ушли", &|| Arc::strong_count(&home.0) == 1);
}
