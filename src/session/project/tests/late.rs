//! Диск завис, и его перестали ждать, а поток с записью жив. Проснётся он когда угодно, и к тому мигу в файле может лежать более новое.
use super::*;
use std::{fs, os::unix::fs::PermissionsExt as _, time::Instant};

/// Личная папка этого стола. Копии ложатся в неё.
fn with_places(desk: &Desk) -> PathBuf {
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places);
    desk.folder.file("Unsaved projects")
}

fn save_as(desk: &Desk, name: &str) {
    let path = desk.file(name);
    desk.act(SAVE_AS, json!({ "path": path })).unwrap();
}

/// Первая запись в копию стоит ещё до очереди файла, вторая, свежее, проходит. Первую отпустили — в копии остаётся вторая.
#[test]
fn a_late_copy_does_not_cover_a_newer_one() {
    let desk = Desk::of_service();
    let (path, _) = desk.open_the_rescued_copy();
    let copy = desk.home.rescued_from().unwrap();
    let late = Work::of(&desk.host, &desk.home);
    desk.mark(3.0);
    let fresh = Work::of(&desk.host, &desk.home);
    let marks = desk.markers();
    assert_eq!(desk.home.take_in(&copy, &fresh), Some(Ok(())));
    // Всё, что в ней было, в копии и так лежит.
    assert_eq!(desk.home.take_in(&copy, &late), Some(Ok(())));
    assert_eq!(markers_in(&path), marks);
    // И убирают её по тому, что в ней есть, а не по тому, что опоздало.
    assert!(copy.holds(&fresh) && !copy.holds(&late));
    // Копию убрали мимо нас. Старое вместо неё не воскрешают и сбережённым не называют.
    fs::remove_file(&path).unwrap();
    assert_eq!(desk.home.take_in(&copy, &late), None);
    assert!(!path.exists());
}

/// Проснулся тот, кто собирался завести новую копию, а работа новее уже в своём файле. Старой копии рядом не появится.
#[test]
fn a_late_new_copy_is_not_made_when_newer_work_is_safe() {
    let desk = Desk::of_service();
    let folder = with_places(&desk);
    desk.mark(1.0);
    let late = Work::of(&desk.host, &desk.home);
    desk.mark(2.0);
    save_as(&desk, "film.fcreator");
    let keep = |work| desk.home.safe_places().keep_calmly(work);
    fs::create_dir(&folder).unwrap();
    // До записи дело и не доходит: программа заканчивается, и убрать за собой поток мог бы не успеть.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let kept = keep(late);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(kept.unwrap_err(), NotKept::Outdated);
}

/// То же, а новее стало, пока старую копию уже писали: её убирают вместе с запиской.
#[test]
fn a_new_copy_that_grew_old_while_it_was_written_is_withdrawn() {
    let desk = Desk::of_service();
    let folder = with_places(&desk);
    fs::create_dir(&folder).unwrap();
    // Замок копии — канал, который можно только читать: открыть его нельзя, пока никто в него не пишет, и запись висит.
    let lock = folder.join(".Untitled.fcreator.lock");
    let made = std::process::Command::new("mkfifo")
        .args(["-m", "444"])
        .arg(&lock)
        .status();
    assert!(made.unwrap().success());
    desk.mark(1.0);
    let late = Work::of(&desk.host, &desk.home);
    let kept = std::thread::scope(|scope| {
        let keeping = scope.spawn(|| desk.home.safe_places().keep_calmly(late));
        let until = Instant::now() + PATIENCE;
        while !folder.join("Untitled.fcreator").exists() {
            assert!(Instant::now() < until, "писать не начали");
            std::thread::sleep(Duration::from_millis(1));
        }
        desk.mark(2.0);
        save_as(&desk, "film.fcreator");
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o666)).unwrap();
        // Кто ждал канала, дальше идёт с ним, а потом система видит, что замок подменили. На занятой машине он успевает и раньше: тогда канала уже нет, и
        // держать нечего.
        let already_gone = |error: std::io::Error| {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "{error}");
        };
        let both = fs::File::options().read(true).write(true).open(&lock);
        let both = both.map_err(already_gone);
        fs::remove_file(&lock).unwrap_or_else(already_gone);
        let kept = keeping.join().unwrap();
        drop(both);
        kept
    });
    assert_eq!(kept.unwrap_err(), NotKept::Outdated);
    let left: Vec<_> = fs::read_dir(&folder).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Более новая работа в безопасности, только если переживёт перезагрузку и если она того же проекта. Иначе старая копия нужна.
#[test]
fn only_lasting_work_of_the_same_project_makes_a_copy_old() {
    let desk = Desk::of_service();
    with_places(&desk);
    desk.mark(1.0);
    let late = || Work::of(&desk.host, &desk.home);
    let [first, second] = [late(), late()];
    desk.mark(2.0);
    let shared = [desk.folder.file("shared")];
    fs::create_dir(&shared[0]).unwrap();
    let places = desk.home.safe_places();
    let in_memory = SafePlaces::of(None, shared).that_live(Lifetime::UntilRestart);
    desk.home.keep_copies_in(in_memory);
    let at_the_end = crate::ending::AtTheEnd::SaveTheFile;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), at_the_end);
    let kept = last.keep(Duration::ZERO, &|| true);
    let is_in_memory = matches!(kept, Err(crate::ending::NotSafe::UntilRestart { .. }));
    assert!(is_in_memory, "{kept:?}");
    places.keep_calmly(first).unwrap();
    // Проект сменили и записали уже другой.
    desk.person_starts_anew();
    desk.mark(3.0);
    save_as(&desk, "next.fcreator");
    places.keep_calmly(second).unwrap();
}

/// Обычная запись обогнать другую того же проекта не может: пока одна не кончилась, вторую не начинают, кто бы о ней ни просил.
#[test]
fn two_saves_of_one_project_never_run_side_by_side() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    desk.mark(1.0);
    let begin = || {
        let (to, about) = (Destination::OwnFile, desk.host.project_turn());
        desk.home
            .begin_save(&desk.host, to, about, None, Cause::kernel())
    };
    let first = begin().ok().unwrap();
    desk.mark(2.0);
    assert!(matches!(begin(), Err(NotBegun::Busy)));
    for scope in [AutosaveScope::Everything, AutosaveScope::Counter] {
        let itself = desk.home.begin_autosave(&desk.host, scope);
        assert!(itself.is_none(), "{scope:?}");
    }
    let writer = AtomicProjectWriter::new();
    first.carry_out(&desk.host, &writer).unwrap();
    begin().unwrap().carry_out(&desk.host, &writer).unwrap();
    assert_eq!(markers_in(&film), desk.markers());
}

/// Правило то же и для файла проекта: на диске, который проснулся, прежняя запись не ложится поверх новой, хотя обе свои. Второй раз начать
/// её здесь позволили нарочно: ядру сказали, что первая не вышла.
#[test]
fn a_late_save_does_not_cover_a_newer_one() {
    let desk = Desk::of_service();
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let writer = AtomicProjectWriter::new();
    let begin = |view| {
        let (to, about) = (Destination::OwnFile, desk.host.project_turn());
        let saving = desk
            .home
            .begin_save(&desk.host, to, about, Some(view), Cause::kernel());
        saving.ok().unwrap()
    };
    // Работа одна и та же, а смотрят на неё иначе: ревизия проекта от этого не растёт.
    let draft = WindowView {
        preview_quality: PreviewQuality::Draft,
    };
    let late = begin(WindowView::USUAL);
    assert!(
        desk.home
            .finish(&desk.host, &late, &Err(StoreError::Superseded))
    );
    begin(draft).carry_out(&desk.host, &writer).unwrap();
    assert!(matches!(late.store(&writer), Err(StoreError::Superseded)));
    let kept = desk.home.read(film).unwrap();
    assert_eq!(kept.view, draft);
}
