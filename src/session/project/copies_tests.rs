//! Копии работы на настоящем диске: где они ложатся, кому о них говорят и когда их не трогают.
use super::*;
use crate::{
    model::{settings::ProjectSettings, time::Time},
    project_file::{load_document, save_document},
    test_support::{DirectEdits as _, TempDir},
};

/// Работа с таким числом меток из проекта `former`.
fn work(markers: u32, former: Option<&Path>) -> Work {
    let mut document = Project::new(ProjectSettings::default());
    for second in 1..=markers {
        let at = Time::try_from_secs_f64(second.into()).unwrap();
        document.add_marker(at).unwrap();
    }
    let named = former.unwrap_or(Path::new("Untitled.fcreator"));
    Work {
        document,
        version: Revision(1),
        name: named.file_stem().unwrap().to_str().unwrap().to_owned(),
        former: former.map(Path::to_owned),
    }
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

fn names(copies: &[PathBuf]) -> Vec<&str> {
    let names = copies.iter().map(|copy| copy.file_name().unwrap());
    names.map(|name| name.to_str().unwrap()).collect()
}

fn opened(copy: &Path) -> KeptCopy {
    let (_, file) = OwnFile::read(copy, None).unwrap();
    KeptCopy::at(copy, &Arc::new(file)).unwrap()
}

#[test]
fn copies_do_not_replace_each_other_and_are_told_about_once() {
    let own = TempDir::new("copies");
    let places = SafePlaces::within(own.path());
    assert!(places.untold(&[]).is_empty(), "папки ещё нет");
    let film = Path::new("/films/Trip.fcreator");
    let first = places.keep(&work(1, Some(film))).unwrap();
    File::open(first.path())
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let second = places.keep(&work(2, Some(film))).unwrap();
    assert_eq!(markers_in(first.path()), 1);
    assert_eq!(markers_in(second.path()), 2);
    let untold = places.untold(&[]);
    assert_eq!(names(&untold), ["Trip 2.fcreator", "Trip.fcreator"]);
    SafePlaces::is_told(second.path());
    assert_eq!(names(&places.untold(&[])), ["Trip.fcreator"]);
    assert!(second.path().exists(), "сама копия остаётся");
    assert_eq!(opened(second.path()).former(), Some(film), "и помнит место");
    first.is_not_needed();
    assert!(places.untold(&[]).is_empty() && !first.path().exists());
}

/// Два окна система закрывает в один миг, и у обоих проект без имени.
#[test]
fn windows_that_end_at_the_same_moment_keep_their_own_copies() {
    let own = TempDir::new("copies-together");
    let places = SafePlaces::within(own.path());
    std::thread::scope(|scope| {
        for markers in 0..8 {
            let places = &places;
            scope.spawn(move || places.keep(&work(markers, None)).unwrap());
        }
    });
    let mut kept: Vec<_> = places
        .untold(&[])
        .iter()
        .map(|copy| markers_in(copy))
        .collect();
    kept.sort_unstable();
    assert_eq!(kept, [0, 1, 2, 3, 4, 5, 6, 7]);
}

/// Копию открыли в другом окне или поправили. Она уже не наша: не убирают её и не переписывают, а о той, что открыта, и не говорят.
#[test]
fn a_copy_in_other_hands_is_left_alone() {
    let own = TempDir::new("copies-in-hands");
    let places = SafePlaces::within(own.path());
    let copy = places.keep(&work(1, None)).unwrap();
    let reader = opened(copy.path());
    assert!(places.untold(&[]).is_empty(), "человек уже смотрит на неё");
    copy.is_not_needed();
    assert!(copy.renew(&work(2, None)).is_err());
    assert_eq!(markers_in(copy.path()), 1);
    reader.let_go();
    let theirs = work(5, None).document;
    save_document(&theirs, copy.path(), &AtomicProjectWriter::new()).unwrap();
    copy.is_not_needed();
    assert!(copy.renew(&work(2, None)).is_err());
    assert_eq!(markers_in(copy.path()), 5);
}

/// Личная папка закрыта или диск под ней полон. Копия ложится рядом с проектом, а нельзя и туда — во временную папку системы. Находит
/// её следующий запуск везде.
#[cfg(unix)]
#[test]
fn a_copy_goes_to_the_first_place_that_takes_it() {
    use std::os::unix::fs::PermissionsExt as _;
    let (own, project, shared) = (
        TempDir::new("copies-own"),
        TempDir::new("copies-project"),
        TempDir::new("copies-shared"),
    );
    let film = project.file("Trip.fcreator");
    let places = SafePlaces::of(Some(own.path().to_owned()), [shared.path().to_owned()]);
    let close = |folder: &TempDir| {
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o500)).unwrap();
    };
    let recent = [film.clone()];
    close(&own);
    let beside = places.keep(&work(1, Some(&film))).unwrap();
    assert_eq!(beside.path(), project.file("Trip (unsaved copy).fcreator"));
    assert_eq!(places.untold(&recent), [beside.path()]);
    SafePlaces::is_told(beside.path());
    close(&project);
    let last = places.keep(&work(2, Some(&film))).unwrap();
    assert!(last.path().starts_with(shared.path()));
    assert_eq!(places.untold(&recent), [last.path()]);
    let ours = fs::read_dir(shared.path()).unwrap().next().unwrap();
    let mode = ours.unwrap().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "чужим сюда хода нет");
    let folder = last.path().parent().unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();
    let refused = places.keep(&work(3, Some(&film))).unwrap_err();
    assert_eq!(refused, NotKept::Disk(ErrorKind::PermissionDenied));
}

/// В общей временной папке под нашим именем лежит чужое: ссылка или открытая всем папка. Работу туда не кладут и оттуда не берут.
#[cfg(unix)]
#[test]
fn a_shared_folder_is_not_trusted_blindly() {
    use std::os::unix::fs::PermissionsExt as _;
    let shared = TempDir::new("copies-trap");
    let places = SafePlaces::of(None, [shared.path().to_owned()]);
    let copy = places.keep(&work(1, None)).unwrap();
    let ours = copy.path().ancestors().nth(2).unwrap().to_owned();
    assert_eq!(places.untold(&[]).len(), 1);
    fs::set_permissions(&ours, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(places.untold(&[]).is_empty());
    assert!(places.keep(&work(2, None)).is_err());
    fs::remove_dir_all(&ours).unwrap();
    let elsewhere = shared.file("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &ours).unwrap();
    assert!(places.keep(&work(3, None)).is_err());
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[test]
fn a_note_about_lost_work_is_found_and_read() {
    let own = TempDir::new("copies-lost");
    let places = SafePlaces::within(own.path());
    let lost = Lost {
        project: "Trip".to_owned(),
        why: "the disk is full".to_owned(),
    };
    let note = places.note_lost(&lost).unwrap();
    assert_eq!(places.lost(), [(note.clone(), lost)]);
    fs::remove_file(note).unwrap();
    assert!(places.lost().is_empty());
}
