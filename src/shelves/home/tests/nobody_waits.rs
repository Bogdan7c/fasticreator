//! Ответ «готово» только на то, что лежит на диске, и ни одна принятая просьба не остаётся без ответа.
use super::*;

/// Личной папки на этом компьютере нет: класть некуда, и об этом говорят сразу, а не после перезапуска, когда вещи уже нет.
#[test]
fn without_a_personal_folder_nothing_is_promised() {
    let home = ShelvesHome::new(ShelfPlaces::default(), Fonts::new());
    let source = TempDir::new("shelves-nowhere");
    fs::write(source.file("Warm.cube"), CUBE).unwrap();
    write_effect(&source.file("flare"), &sample_files());
    fs::write(source.file("mono.ttf"), lettering::DEFAULT_FONT).unwrap();
    for deed in [
        curve("Mine", Easing::Hold, IfTaken::Refuse),
        remove(ShelfName::Curves, "Mine"),
        import(ShelfName::Luts, source.file("Warm.cube"), IfTaken::Refuse),
        import(ShelfName::Effects, source.file("flare"), IfTaken::Refuse),
        import(ShelfName::Fonts, source.file("mono.ttf"), IfTaken::Refuse),
    ] {
        assert_eq!(act(&home, deed.clone()), Err(NotDone::Nowhere), "{deed:?}");
    }
    assert!(curves(&home).is_empty());
    // Полка не просто пуста: класть на неё некуда, и это видно. Человеку при запуске об этом не говорят.
    let seen = home.seen();
    for shelf in [ShelfName::Curves, ShelfName::Fonts, ShelfName::Effects] {
        home.shown(shelf);
        assert_eq!(home.seen().troubles.get(&shelf), Some(&NotDone::Nowhere));
    }
    assert!(seen.contents.curves.is_empty() && home.take_complaints().is_empty());
}

/// Шрифт, копию которого не удалось записать, чужой программе готовым не называют.
#[cfg(unix)]
#[test]
fn a_font_that_was_not_kept_is_a_refusal_for_a_program() {
    let folder = TempDir::new("shelves-font-unkept");
    let home = ShelvesHome::in_folder(folder.path());
    let file = folder.file("mono.ttf");
    fs::write(&file, lettering::DEFAULT_FONT).unwrap();
    // На месте папки шрифтов — файл: завести её нельзя.
    fs::create_dir(folder.file("data")).unwrap();
    fs::write(folder.file("data/fonts"), "not a folder").unwrap();
    let refused = act(&home, import(ShelfName::Fonts, file, IfTaken::Refuse));
    assert!(
        matches!(refused, Err(NotDone::NotWritten { .. })),
        "{refused:?}"
    );
}

/// Запись уже сорвалась, а окно закрылось раньше, чем взяло ответ: о потере говорят на выходе.
#[cfg(unix)]
#[test]
fn an_answer_nobody_took_is_not_forgotten_at_the_end() {
    let folder = TempDir::new("shelves-untaken");
    let home = ShelvesHome::in_folder(folder.path());
    let file = curve_file(&folder);
    std::os::unix::fs::symlink(folder.file("away/curves.json"), &file).unwrap();
    home.ask_as_owner(
        Cause::kernel(),
        curve("Lost", Easing::Hold, IfTaken::Refuse),
    );
    assert!(home.do_asked());
    home.stop_accepting();
    assert!(
        !home.finish(&|| false),
        "вещь потеряна, и молчать об этом нельзя"
    );
    // Сказали один раз.
    assert!(home.finish(&|| false));
}

/// Шрифт подключили, а копию записать не вышло. Окно закрылось раньше, чем об этом сказало: говорит конец работы.
#[cfg(unix)]
#[test]
fn a_font_that_was_not_kept_is_told_at_the_end() {
    let folder = TempDir::new("shelves-font-last");
    let home = ShelvesHome::in_folder(folder.path());
    let file = folder.file("mono.ttf");
    fs::write(&file, lettering::DEFAULT_FONT).unwrap();
    fs::create_dir(folder.file("data")).unwrap();
    fs::write(folder.file("data/fonts"), "not a folder").unwrap();
    // И когда просьбу уже исполнили, и когда её застал сам конец.
    for is_done_before in [true, false] {
        home.ask_as_owner(
            Cause::kernel(),
            import(ShelfName::Fonts, file.clone(), IfTaken::AddNumber),
        );
        assert_eq!(is_done_before && home.do_asked(), is_done_before);
        assert!(
            !home.finish(&|| false),
            "шрифт потерян, и молчать об этом нельзя"
        );
    }
}

/// Одна просьба уронила исполнение: просивший получает отказ, а следующая исполняется тем же потоком.
#[test]
fn the_owner_survives_a_panic() {
    let folder = TempDir::new("shelves-panic");
    let home = ShelvesHome::in_folder(folder.path());
    let every = Duration::from_millis(5);
    let pace = Pace {
        lists: every,
        effects: every,
        templates: every,
        // Проверка его не дождётся: чужое замечают по новостям диска.
        quiet: Duration::from_secs(3600),
    };
    let _hands = ShelfHands::start(&home, pace).unwrap();
    let answer = || {
        let until = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            if let Some((_, answer)) = home.take_answer() {
                return answer;
            }
            assert!(std::time::Instant::now() < until, "ответа нет");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    home.ask_as_owner(Cause::kernel(), Deed::Panic);
    assert_eq!(answer(), Err(NotDone::Broken));
    home.ask_as_owner(
        Cause::kernel(),
        curve("After", Easing::Hold, IfTaken::Refuse),
    );
    assert!(answer().is_ok());
    assert_eq!(curves(&home).len(), 1);
}
