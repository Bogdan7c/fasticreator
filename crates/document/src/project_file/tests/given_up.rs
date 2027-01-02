//! Запись, от которой отступились, и запись, которую не подтвердил диск. Первая файла не трогает, сколько бы ни спала. Вторая честно говорит, что обрыва питания она может и не пережить.
use crate::{
    atomic_file::{faults::folder_fails, reaches_the_disk},
    model::{fixtures::FixtureId, project::Project, time::Time},
    project_file::{
        AtomicProjectWriter, Consent, CounterError, FilePrint, Grounds, Locks, NotStored, Over,
        OwnFile, PreparedFile, ProjectWriter as _, WhileWanted, WriteError, load_document,
        save_document,
    },
    test_support::{TempDir, fixture_project},
};
use std::{fs, io::ErrorKind, path::Path};

const WRITER: AtomicProjectWriter = AtomicProjectWriter::new();

fn film(markers: u32) -> Project {
    let mut project = fixture_project(FixtureId::MixedMedia);
    for second in 1..=markers {
        let at = Time::try_from_secs_f64(second.into()).unwrap();
        project.add_marker(at).unwrap();
    }
    project
}

fn prepared(markers: u32) -> PreparedFile {
    PreparedFile::of(&film(markers)).unwrap()
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

fn in_a_file(folder: &TempDir) -> OwnFile {
    let path = folder.file("film.fcreator");
    save_document(&film(1), &path, &WRITER).unwrap();
    OwnFile::read(&path, &Locks::default()).unwrap().1
}

/// Последний вопрос — «нужна ли ещё эта запись» — задают, когда черновик уже на диске. «Нет» — и файл прежний, место свободно, а черновика не остаётся.
#[test]
fn a_write_nobody_wants_leaves_everything_as_it_was() {
    let folder = TempDir::new("given-up");
    let (path, free) = (folder.file("film.fcreator"), folder.file("free.fcreator"));
    fs::write(&path, "former").unwrap();
    let ours = Over::Known(FilePrint::of(b"former"));
    for (place, over) in [
        (&path, ours),
        (&path, Over::Anything),
        (&free, Over::Nothing),
    ] {
        let refused = WRITER.write(place, b"new", Grounds::new(over, &|| false));
        let is_named = matches!(refused, Err(WriteError::NoLongerWanted { .. }));
        assert!(is_named, "{over:?}: {refused:?}");
    }
    assert_eq!(fs::read(&path).unwrap(), b"former");
    assert!(!free.exists());
    assert_eq!(folder.entries(), ["film.fcreator"]);
}

/// О занятом месте отвечают раньше: передумывать тут не о чем, и «да» на последний вопрос впустую не говорят.
#[test]
fn the_last_question_is_asked_only_when_the_place_is_right() {
    let folder = TempDir::new("given-up-order");
    let path = folder.file("film.fcreator");
    fs::write(&path, "theirs").unwrap();
    let is_asked = std::sync::atomic::AtomicBool::new(false);
    let wanted = || {
        is_asked.store(true, std::sync::atomic::Ordering::Relaxed);
        true
    };
    let ours = Over::Known(FilePrint::of(b"ours"));
    let refused = WRITER.write(&path, b"new", Grounds::new(ours, &wanted));
    assert!(matches!(refused, Err(WriteError::Changed { .. })));
    assert!(!is_asked.into_inner(), "спросили раньше, чем посмотрели");
}

/// То же сквозь файл проекта: и сам проект, и один счёт номеров. Чужим файл после этого не считают.
#[test]
fn a_project_file_survives_what_was_given_up() {
    let folder = TempDir::new("given-up-own");
    let file = in_a_file(&folder);
    let sleeping = WhileWanted {
        writer: &WRITER,
        is_wanted: &|| false,
    };
    let refused = file.save(&prepared(2), Consent::OwnWork, &sleeping);
    assert!(matches!(
        refused,
        Err(NotStored::File(WriteError::NoLongerWanted { .. }))
    ));
    let document = film(1);
    let counted = file.count((&document, document.free_number() + 9), &sleeping);
    assert!(matches!(
        counted,
        Err(NotStored::Counter(CounterError::Unwritable(
            WriteError::NoLongerWanted { .. }
        )))
    ));
    assert_eq!(markers_in(file.real()), 1);
    assert_eq!(file.look_again(), None);
    file.save(&prepared(3), Consent::OwnWork, &WRITER).unwrap();
    assert_eq!(markers_in(file.real()), 3);
}

/// Диск ответил ошибкой на просьбу запомнить имя файла. Файл на месте, но сохранённым его не называют, а чужим не считают: следующая запись проходит.
#[test]
fn a_disk_error_after_the_move_is_told_about() {
    let folder = TempDir::new("not-confirmed");
    let file = in_a_file(&folder);
    let real = file.real().to_owned();
    let fault = folder_fails(real.parent().unwrap(), ErrorKind::StorageFull);
    let stored = file.save(&prepared(2), Consent::OwnWork, &WRITER);
    let is_named = matches!(
        &stored,
        Err(NotStored::File(WriteError::NotConfirmed {
            kind: ErrorKind::StorageFull,
            ..
        }))
    );
    assert!(is_named, "{stored:?}");
    assert_eq!(markers_in(&real), 2, "файл уже новый");
    assert_eq!(file.look_again(), None, "и он свой");
    let document = film(2);
    let counted = file.count((&document, document.free_number() + 9), &WRITER);
    assert!(counted.is_err());
    assert_eq!(file.look_again(), None);
    let free = real.with_file_name("free.fcreator");
    let put = WRITER.write(&free, b"new", Over::Nothing.into());
    assert!(
        matches!(put, Err(WriteError::NotConfirmed { .. })),
        "{put:?}"
    );
    assert_eq!(fs::read(&free).unwrap(), b"new", "положили один раз");
    assert!(reaches_the_disk(&real).is_err());
    drop(fault);
    file.save(&prepared(4), Consent::OwnWork, &WRITER).unwrap();
    assert!(reaches_the_disk(&real).is_ok());
}

/// Файловая система папок не сбрасывает вовсе. Это не ошибка: сохранять на такой диск можно, как и раньше.
#[test]
fn a_disk_that_cannot_sync_folders_still_saves() {
    for kind in [ErrorKind::Unsupported, ErrorKind::InvalidInput] {
        let folder = TempDir::new("cannot-sync");
        let file = in_a_file(&folder);
        let _fault = folder_fails(file.real().parent().unwrap(), kind);
        file.save(&prepared(2), Consent::OwnWork, &WRITER).unwrap();
        assert!(reaches_the_disk(file.real()).is_ok(), "{kind:?}");
        assert_eq!(markers_in(file.real()), 2);
    }
}
