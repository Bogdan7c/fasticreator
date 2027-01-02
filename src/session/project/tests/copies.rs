//! Копия — последнее, что есть у человека. Её убирает только тот, кто подтвердил ту же работу в другом надёжном месте, а открывают именно ту,
//! которую выбрали.
use super::{meanwhile::BusyOnce, *};
use std::{fs, os::unix::fs::PermissionsExt as _};

/// Спасённую копию открыли и часть монтажа убрали. Программа просит новый проект, отложив работу, а окно занято. Прежняя копия цела, и
/// нынешняя работа лежит отдельно. Попросили снова, проект сменился — своя копия осталась одна, последняя, и спросят об одной. А спасённая лежит,
/// какой её открыли: убирать её не за что, проект так и не сохранили.
#[test]
fn a_refused_change_leaves_the_rescued_copy_whole() {
    let home = ProjectHome::default();
    let own = Arc::new(ReplacesItself::new(home.clone()));
    let desk = Desk::with(home, Arc::new(BusyOnce::before(own.clone())));
    own.serve(&desk.host);
    let (copy, _) = desk.open_the_rescued_copy();
    let whole = fs::read(&copy).unwrap();
    desk.session.undo(desk.owner).unwrap();
    desk.mark(4.0);
    desk.mark(5.0);
    let marks = desk.markers();
    let keep = json!({ "unsaved": "keep_copy" });

    let refused = desk.act(NEW, keep.clone()).unwrap_err();
    assert_eq!(refused.code, RefusalCode::Busy);
    assert_eq!(fs::read(&copy).unwrap(), whole, "прежнюю копию затёрли");
    let places = desk.home.safe_places();
    let kept = places.untold(&[]);
    let fresh: Vec<_> = kept.iter().filter(|path| **path != copy).collect();
    assert_eq!(fresh.len(), 1, "{kept:?}");
    assert_eq!(markers_in(fresh[0]), marks);
    // О том, где её работа, программа узнаёт и из отказа.
    assert_eq!(refused.details.get("kept_copy"), Some(&json!(fresh[0])));

    desk.mark(6.0);
    desk.act(NEW, keep).unwrap();
    let left = places.untold(&[]);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_ne!(left[0], copy);
    assert_eq!(markers_in(&left[0]), marks + 1);
    assert_eq!(fs::read(&copy).unwrap(), whole);
    assert_eq!(projects_in(copy.parent().unwrap()), 2);
}

fn projects_in(folder: &Path) -> usize {
    let names = fs::read_dir(folder).unwrap();
    let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| !name.starts_with('.')).count()
}

/// Час работы без имени: автосохранению писать некуда, и диска оно не трогает. Система раз за разом просит закончить, а человек остаётся. Копия всё
/// это время одна, последняя, и следующий запуск спросит об одной.
#[test]
fn copies_of_a_nameless_project_do_not_pile_up() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    let own_file = crate::ending::AtTheEnd::AskAutosaving;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    let folder = desk.folder.file("Unsaved projects");
    for minute in 1..=60 {
        desk.mark(f64::from(minute));
        let itself = desk
            .home
            .begin_autosave(&desk.host, AutosaveScope::Everything);
        assert!(itself.is_none());
        if minute < 10 {
            assert!(!folder.exists(), "{minute}");
            continue;
        }
        last.keep(PATIENCE, &|| false).unwrap();
        assert_eq!(projects_in(&folder), 1, "{minute}");
        let kept = places.untold(&[]);
        assert_eq!(kept.len(), 1, "{minute}");
        assert_eq!(markers_in(&kept[0]), desk.markers());
    }
}

/// Спасённую работу открыли и ничего в ней не поменяли. Просят сберечь — второй такой же не кладут, и спросят о той же самой. Поменяли — новая
/// ложится рядом, и спросят уже о ней одной.
#[test]
fn a_rescued_copy_left_as_it_was_is_not_doubled() {
    let desk = Desk::of_service();
    let copy = desk.open_the_rescued_copy_as_it_is();
    let places = desk.home.safe_places();
    let own_file = crate::ending::AtTheEnd::AskAutosaving;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    let mut keep = || {
        let kept = last.keep(PATIENCE, &|| false).unwrap();
        let crate::ending::Kept::Aside { copy, .. } = kept else {
            panic!("файла у проекта нет");
        };
        copy
    };
    assert_eq!(keep(), copy);
    assert_eq!(projects_in(copy.parent().unwrap()), 1);
    // Открытую копию держим мы сами: спросить о ней сможет только следующий запуск.
    desk.home.let_go();
    assert_eq!(places.untold(&[]), std::slice::from_ref(&copy));
    desk.mark(2.0);
    let changed = keep();
    assert_ne!(changed, copy);
    assert_eq!(projects_in(copy.parent().unwrap()), 2);
    // Программа ушла — и следующий запуск спросит об одной, последней.
    desk.home.let_go();
    assert_eq!(places.untold(&[]), [changed]);
}

/// Программа закрылась по просьбе системы, и её запустили снова: открыли последнюю копию и поправили ещё раз.
pub(super) fn next_launch_after(desk: &Desk, seconds: f64) -> PathBuf {
    desk.mark(seconds);
    let own_file = crate::ending::AtTheEnd::AskAutosaving;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    let Ok(crate::ending::Kept::Aside { copy, .. }) = last.keep(PATIENCE, &|| false) else {
        panic!("файла у проекта нет");
    };
    desk.home.let_go();
    let found = desk.home.safe_places().untold(&[]);
    assert_eq!(found, std::slice::from_ref(&copy), "спрашивают об одной");
    let next = Next::File(Box::new(desk.home.read(copy.clone()).unwrap()));
    let parting = desk.host.parting_with_all();
    desk.home.replace(&desk.host, next, parting).unwrap();
    copy
}

/// Спасённую работу открывают запуск за запуском, правят и не сохраняют. До первой записи в файл лежат все, а с ней уходят тоже все. Под именем
/// одной из них за это время лёг чужой проект — он не наш, и его не трогают.
#[test]
fn the_first_save_takes_the_whole_chain_of_copies() {
    for is_one_foreign in [false, true] {
        let desk = Desk::of_service();
        desk.home
            .keep_copies_in(SafePlaces::within(desk.folder.path()));
        let chain = [1.0, 2.0, 3.0, 4.0].map(|second| next_launch_after(&desk, second));
        let folder = chain[0].parent().unwrap();
        assert_eq!(projects_in(folder), 4);
        let foreign = fs::read(&chain[3]).unwrap();
        if is_one_foreign {
            fs::write(&chain[1], &foreign).unwrap();
        }
        desk.mark(5.0);
        desk.act(SAVE_AS, json!({ "path": desk.file("film.fcreator") }))
            .unwrap();
        let left = chain.iter().filter(|copy| copy.exists());
        let left: Vec<_> = left.collect();
        if is_one_foreign {
            assert_eq!(left, [&chain[1]]);
            assert_eq!(fs::read(&chain[1]).unwrap(), foreign);
        } else {
            assert!(left.is_empty(), "{left:?}");
            // Ответы о них отслужили тоже: их убирает следующий запуск.
            assert!(desk.home.safe_places().untold(&[]).is_empty());
            assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
        }
    }
}

/// Записали прямо в последнюю копию: она теперь проект, а прежние уходят.
#[test]
fn saving_into_the_last_copy_takes_the_rest_of_the_chain() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    let [first, last] = [1.0, 2.0].map(|second| next_launch_after(&desk, second));
    desk.mark(3.0);
    let seen = FilePrint::on_disk(&last).unwrap().unwrap();
    let to = Destination::replacing(&last, seen);
    write(
        &desk.host,
        &desk.home,
        to,
        desk.host.project_turn(),
        Cause::kernel(),
    )
    .unwrap();
    assert!(!first.exists());
    assert_eq!(markers_in(&last), desk.markers());
}

/// Запись в файл сорвалась — цепочка лежит вся.
#[test]
fn a_failed_save_takes_no_copy_of_the_chain() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    let chain = [1.0, 2.0].map(|second| next_launch_after(&desk, second));
    let closed = desk.file("closed");
    fs::create_dir(&closed).unwrap();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o500)).unwrap();
    let to = format!("{}/film.fcreator", closed.display());
    desk.act(SAVE_AS, json!({ "path": to })).unwrap_err();
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(chain.iter().all(|copy| copy.exists()));
}

/// На диске места нет, и копия ложится в память. Следующая заменяет её, а ту, что лежит на диске, — нет: перезагрузку переживёт она одна.
#[test]
fn a_copy_in_memory_does_not_replace_one_on_the_disk() {
    let desk = Desk::of_service();
    let places = SafePlaces::within(desk.folder.path());
    desk.home.keep_copies_in(places.clone());
    let own_file = crate::ending::AtTheEnd::AskAutosaving;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    desk.mark(1.0);
    last.keep(PATIENCE, &|| false).unwrap();
    let on_disk = places.untold(&[]).remove(0);
    let memory = desk.folder.file("memory");
    fs::create_dir(&memory).unwrap();
    let lives = |place: &Path| match place.components().any(|part| part.as_os_str() == "memory") {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    };
    let both = SafePlaces::of(Some(desk.folder.path().to_owned()), [memory]).that_answer(lives);
    desk.home.keep_copies_in(both);
    let allow = |mode| {
        let folder = on_disk.parent().unwrap();
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    allow(0o500);
    let kept = [2.0, 3.0].map(|second| {
        desk.mark(second);
        last.keep(PATIENCE, &|| false)
    });
    allow(0o700);
    let [_, Err(crate::ending::NotSafe::UntilRestart { copy, .. })] = kept else {
        panic!("{kept:?}");
    };
    assert_eq!(projects_in(copy.parent().unwrap()), 1);
    assert_eq!(markers_in(&copy), desk.markers());
    assert_eq!(markers_in(&on_disk), desk.markers() - 2);
}

/// Места не стало: новая копия не легла. Прежняя цела, отказ называет причину, и открыт по-прежнему этот проект.
#[test]
fn a_full_disk_costs_no_copy() {
    let desk = Desk::of_service();
    desk.home
        .keep_copies_in(SafePlaces::within(desk.folder.path()));
    let own_file = crate::ending::AtTheEnd::SaveTheFile;
    let mut last = crate::ending::LastSave::new(desk.host.clone(), desk.home.clone(), own_file);
    desk.mark(1.0);
    let Ok(crate::ending::Kept::Aside { copy, .. }) = last.keep(PATIENCE, &|| false) else {
        panic!("первая копия не легла");
    };
    let former = fs::read(&copy).unwrap();
    desk.mark(2.0);
    let marks = desk.markers();
    let folder = copy.parent().unwrap();
    let allow = |mode| fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    let lost = last.keep(PATIENCE, &|| false);
    let refused = desk.act(NEW, json!({ "unsaved": "keep_copy" }));
    allow(0o700);
    assert!(
        matches!(lost, Err(crate::ending::NotSafe::Nowhere(_))),
        "{lost:?}"
    );
    let refused = refused.unwrap_err();
    assert_eq!(refused.reason.as_deref(), Some(reasons::FILE_NOT_WRITTEN));
    assert_eq!(fs::read(&copy).unwrap(), former);
    assert_eq!(desk.markers(), marks);
    assert_eq!(projects_in(folder), 1);
}

/// Диск, на котором, пока пишут проект, что-то происходит и с другими файлами.
struct MeanwhileOnDisk(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl ProjectWriter for MeanwhileOnDisk {
    fn write(
        &self,
        path: &Path,
        bytes: &[u8],
        over: Grounds<'_>,
    ) -> Result<SystemTime, WriteError> {
        if let Some(act) = self.0.lock().unwrap().take() {
            act();
        }
        AtomicProjectWriter::new().write(path, bytes, over)
    }
}

/// Самую свежую копию выбрали, а пока записывали нынешний проект, под её именем оказался другой. Его не открывают: просили не о нём.
#[test]
fn the_newest_copy_is_the_one_that_was_chosen() {
    let disk = Arc::new(MeanwhileOnDisk(Mutex::default()));
    let home = ProjectHome::written_by(disk.clone());
    let replaces = Arc::new(ReplacesItself::new(home.clone()));
    let desk = Desk::with(home, replaces.clone());
    replaces.serve(&desk.host);
    let film = desk.file("film.fcreator");
    desk.act(SAVE_AS, json!({ "path": film })).unwrap();
    let places = SafePlaces::within(&desk.file("kept"));
    desk.home.keep_copies_in(places.clone());
    desk.mark(1.0);
    let copy = places.keep_calmly(Work::of(&desk.host, &desk.home));
    let copy = copy.unwrap().path().to_owned();
    desk.mark(2.0);
    let marks = desk.markers();
    let theirs = desk.file("theirs.fcreator");
    let other = Project::new(ProjectSettings::default());
    save_document(&other, &theirs, &AtomicProjectWriter::new()).unwrap();
    let onto = copy.clone();
    *disk.0.lock().unwrap() = Some(Box::new(move || {
        fs::rename(&theirs, &onto).unwrap();
    }));

    let input = json!({ "copy": "newest", "unsaved": "save" });
    let refused = desk.act(OPEN, input).unwrap_err();
    assert_eq!(
        refused.reason.as_deref(),
        Some(reasons::FILE_CHANGED_OUTSIDE)
    );
    assert_eq!(refused.field.as_deref(), Some("copy"));
    assert_eq!(desk.markers(), marks, "проект прежний");
    assert_eq!(desk.home.path().as_ref(), Some(&film));
    assert_eq!(markers_in(&film), marks);
    assert_eq!(markers_in(&copy), 0, "подмена цела");
}

/// Личная папка закрыта, и копия легла рядом с проектом. Открыли проект из другой папки — хозяин помнит, где копия.
#[test]
fn a_copy_beside_a_former_project_is_still_found() {
    let desk = Desk::of_service();
    let [one, two] = ["one", "two"].map(|name| {
        let folder = desk.file(name);
        fs::create_dir(&folder).unwrap();
        folder.join("film.fcreator")
    });
    desk.act(SAVE_AS, json!({ "path": two })).unwrap();
    desk.act(SAVE_AS, json!({ "path": one })).unwrap();
    let own = desk.file("own");
    fs::create_dir(&own).unwrap();
    fs::set_permissions(&own, fs::Permissions::from_mode(0o500)).unwrap();
    desk.home.keep_copies_in(SafePlaces::within(&own));
    desk.mark(1.0);
    let marks = desk.markers();
    let open = json!({ "path": two, "unsaved": "keep_copy" });
    let kept = desk.act(OPEN, open).unwrap()["kept_copy"].clone();
    assert!(kept.as_str().unwrap().contains("/one/"), "{kept}");
    let again = json!({ "path": two });
    desk.act(OPEN, again).unwrap();

    desk.act(OPEN, json!({ "copy": "newest" })).unwrap();
    assert_eq!(desk.markers(), marks);
}
