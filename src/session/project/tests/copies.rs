//! Копия — последнее, что есть у человека. Её убирает только тот, кто подтвердил ту же работу в другом надёжном месте, а открывают именно ту,
//! которую выбрали.
use super::{meanwhile::BusyOnce, *};
use std::{fs, os::unix::fs::PermissionsExt as _};

/// Спасённую копию открыли и часть монтажа убрали. Программа просит новый проект, отложив работу, а окно занято. Прежняя копия цела, и
/// нынешняя работа лежит отдельно: какую из них оставить, ещё не решено. Попросили снова, проект сменился — осталась одна, последняя.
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

    desk.act(NEW, keep).unwrap();
    let left = places.untold(&[]);
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(markers_in(&left[0]), marks);
    assert!(!copy.exists() || left[0] == copy, "лишнюю убрали");
}

/// Диск, на котором, пока пишут проект, что-то происходит и с другими файлами.
struct MeanwhileOnDisk(Mutex<Option<Box<dyn FnOnce() + Send>>>);

impl ProjectWriter for MeanwhileOnDisk {
    fn write(&self, path: &Path, bytes: &[u8], over: Over) -> Result<SystemTime, WriteError> {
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
