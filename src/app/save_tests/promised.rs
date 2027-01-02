//! «Your version is kept as a copy» говорят, только когда она и правда лежит. Пока читали чужую версию, с копией могло случиться что угодно.
use super::{
    close::{saved_and_edited, wait_for_close},
    foreign::{foreign, markers_in, save, writer},
    *,
};
use crate::session::project::{Lifetime, SafePlaces, slow_file::SlowFile};
use std::{path::Path, time::Instant};

const PATIENCE: Duration = Duration::from_secs(60);

/// Файл с двумя метками подменила другая программа, и человек просит открыть её версию. Своя уже лежит копией, а чужую дочитать не дают. Отдаёт и путь копии.
fn while_theirs_is_read(
    (folder, own): (&TempDir, &TempDir),
    meanwhile: impl FnOnce(&Path),
) -> (EditorApp, SafePlaces) {
    let path = folder.file("film.fcreator");
    let mut app = saved_and_edited(&path, writer());
    let places = SafePlaces::within(own.path());
    app.keep_copies_in(places.clone());
    fs::write(&path, foreign(5)).unwrap();
    save(&mut app);
    assert!(app.save.stuck().is_some());
    fs::remove_file(&path).unwrap();
    let slow = SlowFile::at(path, foreign(5));
    app.answer_file_question(FileChoice::OpenTheirs);
    let until = Instant::now() + PATIENCE;
    while app.save.opening().is_none() {
        assert!(Instant::now() < until, "чужую версию не открывают");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
    // Искать её, как ищет следующий запуск, сейчас нельзя: он заглянул бы и в сам файл проекта, а тот не дочитать.
    slow.while_it_is_read(|| {
        let copy = own.file("Unsaved projects/film.fcreator");
        assert_eq!(markers_in(&copy), 2, "копия легла");
        meanwhile(&copy);
    });
    app.wait_for_opening();
    app.controller.home().wait_until_tidy();
    app.pump_save();
    let until = Instant::now() + PATIENCE;
    while app.state.last_notice.is_none() {
        assert!(Instant::now() < until, "человеку ничего не сказали");
        app.pump_save();
        std::thread::sleep(Duration::from_millis(2));
    }
    (app, places)
}

/// Копия пропала или на её месте оказалось чужое. Её кладут ещё раз, и только потом открывают чужую версию. Путь, который называют человеку, — настоящий.
#[test]
fn a_promised_copy_that_is_gone_is_written_again() {
    let gone: fn(&Path) = |copy| fs::remove_file(copy).unwrap();
    let another: fn(&Path) = |copy| fs::write(copy, foreign(7)).unwrap();
    for (what, happens) in [("пропала", gone), ("подменили", another)] {
        let (folder, own) = (TempDir::new("promised"), TempDir::new("promised-own"));
        let (app, places) = while_theirs_is_read((&folder, &own), happens);
        assert_eq!(app.document().markers().len(), 5, "{what}: чужая открыта");
        let kept = app.state.notice_detail().map(std::path::PathBuf::from);
        let kept = kept.unwrap_or_else(|| panic!("{what}: о копии не сказали"));
        assert!(kept.exists(), "{what}: обещанной копии нет");
        assert_eq!(markers_in(&kept), 2, "{what}");
        assert!(
            places.untold(&[]).contains(&kept),
            "{what}: о ней не спросят"
        );
    }
}

/// То же, а класть её больше некуда. Чужую версию не открывают: своя осталась только здесь.
#[cfg(unix)]
#[test]
fn a_promised_copy_that_cannot_be_written_again_keeps_the_project_open() {
    use std::os::unix::fs::PermissionsExt as _;
    let (folder, own) = (
        TempDir::new("promised-not"),
        TempDir::new("promised-not-own"),
    );
    let close = |folder: &Path| {
        fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();
    };
    let (app, _) = while_theirs_is_read((&folder, &own), |copy| {
        fs::remove_file(copy).unwrap();
        close(copy.parent().unwrap());
        close(folder.path());
    });
    for closed in [own.file("Unsaved projects"), folder.path().to_owned()] {
        fs::set_permissions(closed, fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert_eq!(app.document().markers().len(), 2, "свою версию потеряли");
    let notice = app.state.last_notice.as_deref().unwrap();
    assert!(notice.contains("could not be kept"), "{notice}");
}

/// Проект сохранили в память компьютера и закрыли окно обычным образом. Закрыть — не значит отказаться: перезагрузка сотрёт файл, и о копии на диске спросят.
#[test]
fn closing_a_project_saved_in_memory_keeps_its_copy_on_offer() {
    let (folder, own) = (
        TempDir::new("closed-memory"),
        TempDir::new("closed-memory-own"),
    );
    let in_memory = folder.file("in-memory");
    fs::create_dir(&in_memory).unwrap();
    let film = in_memory.join("film.fcreator");
    let places = SafePlaces::within(own.path());
    let places = places.that_answer(|folder| match folder.ends_with("in-memory") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    });
    let mut app = app_with_files(None, Some(film.clone()), writer());
    app.keep_copies_in(places.clone());
    edit_document(&mut app, 1.0);
    app.save.copy_is_due();
    wait_for_save(&mut app);
    let copy = places.untold(&[]).remove(0);
    save(&mut app);
    app.request_close();
    wait_for_close(&Context::default(), &mut app, 1.0);
    drop(app);
    let films = [film.clone()];
    assert!(places.untold(&films).is_empty(), "пока файл цел, молчат");
    fs::remove_file(film).unwrap();
    assert_eq!(places.untold(&films), [copy], "перезагрузили");
}
