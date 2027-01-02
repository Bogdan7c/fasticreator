//! Диск завис, и его перестали ждать, а поток с записью жив. Проснётся он когда угодно, и к тому мигу в файле может лежать более новое.
use super::*;
use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    sync::{Mutex, mpsc},
};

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

/// Копию пишут один раз. Новая работа ложится рядом, а прежняя своя цела, пока новая не легла и не сверена. Спасённую, с которой проект открыли,
/// новая копия не заменяет вовсе.
#[test]
fn a_copy_is_written_once() {
    let desk = Desk::of_service();
    let (path, marks) = desk.open_the_rescued_copy();
    let before = fs::read(&path).unwrap();
    let keep = || {
        let work = Arc::new(Work::of(&desk.host, &desk.home));
        let kept = desk
            .home
            .put_somewhere(&work, Lifetime::Lasting, &|| PATIENCE);
        (work, kept.unwrap())
    };
    let (_, kept) = keep();
    assert_ne!(kept.path(), path);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(markers_in(kept.path()), marks);
    // Лежит уже ровно эта работа: второй раз её не пишут.
    assert!(keep().1.is_same(&kept));
    desk.mark(3.0);
    let (work, next) = keep();
    // Новую копию унесли мимо нас, и прежняя своя — последнее, что есть.
    let aside = desk.file("carried away.fcreator");
    fs::rename(next.path(), &aside).unwrap();
    desk.home.is_safe_in_copy(work.turn, &next);
    assert_eq!(markers_in(kept.path()), marks);
    fs::rename(&aside, next.path()).unwrap();
    desk.home.is_safe_in_copy(work.turn, &next);
    assert!(!kept.path().exists());
    assert_eq!(markers_in(next.path()), marks + 1);
    assert_eq!(fs::read(&path).unwrap(), before);
    // Проект лёг в свой файл — и копий не остаётся.
    save_as(&desk, "film.fcreator");
    assert!(!path.exists() && !next.path().exists());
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
    fs::create_dir_all(&folder).unwrap();
    // До записи дело и не доходит: программа заканчивается, и убрать за собой поток мог бы не успеть.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    let kept = keep(late);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(kept.unwrap_err(), NotKept::Outdated);
}

/// То же, а новее стало, пока старую копию уже писали: её убирают вместе с запиской.
///
/// Писавший останавливается сам, записав копию, и ждёт: ни часов, ни удачи планировщика здесь нет.
#[test]
fn a_new_copy_that_grew_old_while_it_was_written_is_withdrawn() {
    let desk = Desk::of_service();
    let folder = with_places(&desk);
    desk.mark(1.0);
    let (tell_written, written) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel::<()>();
    let may_go_on = Mutex::new(may_go_on);
    let late = Work::of(&desk.host, &desk.home).pausing_when_written(move || {
        tell_written.send(()).unwrap();
        may_go_on.lock().unwrap().recv().unwrap();
    });
    let kept = std::thread::scope(|scope| {
        let keeping = scope.spawn(|| {
            let places = desk.home.safe_places();
            places.keep_alone(&Arc::new(late), Lifetime::Lasting, &|| Duration::MAX)
        });
        written.recv().expect("копию не записали");
        assert!(folder.join("Untitled.fcreator").exists());
        desk.mark(2.0);
        save_as(&desk, "film.fcreator");
        go_on.send(()).unwrap();
        keeping.join().unwrap()
    });
    assert_eq!(kept.unwrap_err(), NotKept::Outdated);
    // Пока копию писали, записка о новом месте была ещё нужна. Её уберёт следующий запуск.
    let left = || {
        let left = fs::read_dir(&folder).unwrap();
        let left = left.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        left.collect::<Vec<_>>()
    };
    let is_note = |name: &String| name.ends_with(".saved-to");
    assert!(left().iter().all(is_note), "{:?}", left());
    desk.home.safe_places().untold(&[]);
    assert!(left().is_empty(), "{:?}", left());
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
