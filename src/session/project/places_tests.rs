//! Копии работы на настоящем диске: где они ложатся, кому о них говорят и когда их не трогают.
use super::*;
use crate::{
    model::{project::Project, settings::ProjectSettings, time::Time},
    project_file::{AtomicProjectWriter, Locks, OwnFile, load_document, save_document},
    test_support::{DirectEdits as _, TempDir},
};
use kernel::{Moment, WorkVersion};
use std::{fs::File, time::SystemTime};

/// Работа с таким числом меток из проекта `former`.
fn work(markers: u32, former: Option<&Path>) -> Work {
    let mut document = Project::new(ProjectSettings::default());
    for second in 1..=markers {
        let at = Time::try_from_secs_f64(second.into()).unwrap();
        document.add_marker(at).unwrap();
    }
    let named = former.unwrap_or(Path::new("Untitled.fcreator"));
    let name = named.file_stem().unwrap().to_str().unwrap();
    Work::for_tests(document, moment(markers.into()), name, former)
}

/// Сколько сделано, столько и маркеров, а ветку здесь не выбирают.
const fn moment(work: u64) -> Moment {
    Moment {
        work: WorkVersion(work),
        choices: 0,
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
    let (loaded, file) = OwnFile::read(copy, &Locks::default()).unwrap();
    KeptCopy::opened(copy, &Arc::new(file), &loaded).unwrap()
}

#[test]
fn copies_do_not_replace_each_other_and_are_told_about_once() {
    let own = TempDir::new("copies");
    let places = SafePlaces::within(own.path());
    assert!(places.untold(&[]).is_empty(), "папки ещё нет");
    let film = Path::new("/films/Trip.fcreator");
    let first = places.keep_calmly(work(1, Some(film))).unwrap();
    File::open(first.path())
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let second = places.keep_calmly(work(2, Some(film))).unwrap();
    assert_eq!(markers_in(first.path()), 1);
    assert_eq!(markers_in(second.path()), 2);
    let untold = places.untold(&[]);
    assert_eq!(names(&untold), ["Trip 2.fcreator", "Trip.fcreator"]);
    places.remembers(second.work(), Decided::Shown);
    assert_eq!(names(&places.untold(&[])), ["Trip.fcreator"]);
    assert!(second.path().exists(), "сама копия остаётся");
    assert_eq!(opened(second.path()).former(), Some(film), "и помнит место");
    assert_eq!(first.remove(&|| true), TakenAway::Gone);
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
            scope.spawn(move || places.keep_calmly(work(markers, None)).unwrap());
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

/// Копию открыли в другом окне или поправили. Она уже не наша: убирать её нельзя, а о той, что открыта, и не говорят.
#[test]
fn a_copy_in_other_hands_is_left_alone() {
    let own = TempDir::new("copies-in-hands");
    let places = SafePlaces::within(own.path());
    let copy = places.keep_calmly(work(1, None)).unwrap();
    // Окно, которое её положило, закрыли.
    copy.let_go();
    let reader = opened(copy.path());
    let seen_beside = places.untold_now(&[]);
    assert!(seen_beside.is_empty(), "человек уже смотрит на неё");
    copy.remove(&|| true);
    assert_eq!(markers_in(copy.path()), 1);
    reader.let_go();
    let theirs = work(5, None).project.document;
    save_document(&theirs, copy.path(), &AtomicProjectWriter::new()).unwrap();
    copy.remove(&|| true);
    assert_eq!(markers_in(copy.path()), 5);
}

/// Копия больше не нужна, а убрать её сейчас нельзя: не запереть, и не узнать, не открыта ли она у кого. О ней помнят и пробуют снова.
#[test]
fn a_copy_that_cannot_be_removed_yet_is_not_forgotten() {
    let own = TempDir::new("copies-refused");
    let places = SafePlaces::within(own.path());
    let copy = places.keep_calmly(work(1, None)).unwrap();
    copy.let_go();
    // На месте замка стоит папка: завести его негде.
    let name = copy.path().file_name().unwrap().to_str().unwrap();
    let lock = copy.path().with_file_name(format!(".{name}.lock"));
    std::fs::create_dir(&lock).unwrap();
    assert_eq!(copy.remove(&|| true), TakenAway::NotYet);
    assert!(copy.path().exists());
    std::fs::remove_dir(&lock).unwrap();
    assert_eq!(copy.remove(&|| true), TakenAway::Gone);
    assert!(!copy.path().exists());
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
    let places = places.that_live(Lifetime::Lasting);
    let close = |folder: &TempDir| {
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o500)).unwrap();
    };
    let recent = [film.clone()];
    close(&own);
    let beside = places.keep_calmly(work(1, Some(&film))).unwrap();
    assert_eq!(beside.path(), project.file("Trip (unsaved copy).fcreator"));
    assert_eq!(places.untold(&recent), [beside.path()]);
    // Личная папка закрыта, и ответ запоминают во временной.
    places.remembers(beside.work(), Decided::Shown);
    close(&project);
    let last = places.keep_calmly(work(2, Some(&film))).unwrap();
    assert!(last.path().starts_with(shared.path()));
    assert_eq!(places.untold(&recent), [last.path()]);
    let ours = fs::read_dir(shared.path()).unwrap().next().unwrap();
    let mode = ours.unwrap().metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "чужим сюда хода нет");
    let folder = last.path().parent().unwrap();
    fs::set_permissions(folder, fs::Permissions::from_mode(0o500)).unwrap();
    let refused = places.keep_calmly(work(3, Some(&film))).unwrap_err();
    assert_eq!(refused, NotKept::Disk(ErrorKind::PermissionDenied));
    // Иначе папку после проверки не убрать.
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
}

/// В общей временной папке под нашим именем лежит чужое: ссылка или открытая всем папка. Работу туда не кладут и оттуда не берут.
#[cfg(unix)]
#[test]
fn a_shared_folder_is_not_trusted_blindly() {
    use std::os::unix::fs::PermissionsExt as _;
    let shared = TempDir::new("copies-trap");
    let places = SafePlaces::of(None, [shared.path().to_owned()]).that_live(Lifetime::Lasting);
    let copy = places.keep_calmly(work(1, None)).unwrap();
    let ours = copy.path().ancestors().nth(2).unwrap().to_owned();
    assert_eq!(places.untold(&[]).len(), 1);
    fs::set_permissions(&ours, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(places.untold(&[]).is_empty());
    assert!(places.keep_calmly(work(2, None)).is_err());
    fs::remove_dir_all(&ours).unwrap();
    let elsewhere = shared.file("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &ours).unwrap();
    assert!(places.keep_calmly(work(3, None)).is_err());
    assert!(fs::read_dir(&elsewhere).unwrap().next().is_none());
}

#[test]
fn a_note_about_lost_work_is_found_and_read() {
    let own = TempDir::new("copies-lost");
    let places = SafePlaces::within(own.path());
    let lost = Lost {
        project: "Trip".to_owned(),
        why: "the disk is full".to_owned(),
        copy: None,
        marks: WorkMarks::default(),
    };
    let note = places.note_lost(&lost).unwrap();
    assert_eq!(places.lost(), [(note.clone(), lost)]);
    fs::remove_file(note).unwrap();
    assert!(places.lost().is_empty());
}

/// Проект закрыт от чужих, а папка у него общая. Копия рядом с ним закрыта так же.
#[cfg(unix)]
#[test]
fn a_copy_is_not_more_open_than_the_project() {
    use std::os::unix::fs::PermissionsExt as _;
    let project = TempDir::new("copies-closed");
    let film = project.file("Trip.fcreator");
    let places = SafePlaces::default().that_live(Lifetime::Lasting);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    for (theirs, ours) in [(0o600, 0o600), (0o664, 0o600), (0o400, 0o400)] {
        fs::write(&film, "").unwrap();
        fs::set_permissions(&film, fs::Permissions::from_mode(theirs)).unwrap();
        let copy = places.keep_calmly(work(1, Some(&film))).unwrap();
        assert_eq!(mode(copy.path()), ours, "{theirs:o}");
        fs::remove_file(copy.path()).unwrap();
        fs::remove_file(&film).unwrap();
    }
}

/// Записка о копии, которой не пережить перезагрузки. Компьютер не выключали — копия на месте, и пропажи никакой нет. Перезагрузили —
/// о пропаже скажут.
#[test]
fn a_copy_that_outlived_the_restart_is_not_lost() {
    let own = TempDir::new("copies-outlived");
    let places = SafePlaces::within(own.path());
    let copy = places.keep_calmly(work(1, None)).unwrap();
    let lost = Lost {
        project: "Untitled".to_owned(),
        why: "the disk is full".to_owned(),
        copy: Some(copy.path().to_owned()),
        marks: WorkMarks::default(),
    };
    let note = places.note_lost(&lost).unwrap();
    assert!(places.lost().is_empty() && !note.exists());
    let note = places.note_lost(&lost).unwrap();
    fs::remove_file(copy.path()).unwrap();
    assert_eq!(places.lost(), [(note.clone(), lost.clone())]);
    // Под тем же именем уже другая записка: убирать её не нам.
    let other = Lost {
        project: "Trip".to_owned(),
        ..lost.clone()
    };
    fs::write(&note, serde_json::to_vec(&other).unwrap()).unwrap();
    SafePlaces::forget_lost(&note, &lost).unwrap();
    assert_eq!(places.lost(), [(note, other)]);
}

/// Система и правда говорит, что лежит в памяти, а что на диске. Папки может ещё и не быть.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_in_memory_is_told_from_a_folder_on_a_disk() {
    let lives = |folder: &str| lifetime_on_disk(Path::new(folder));
    assert_eq!(
        lives("/dev/shm/there is no such folder"),
        Lifetime::UntilRestart
    );
    assert_eq!(lives(env!("CARGO_MANIFEST_DIR")), Lifetime::Lasting);
}

/// Система об этой папке не ответила. «Живёт долго» из этого не следует.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_the_system_is_silent_about_is_not_lasting() {
    use std::os::unix::fs::PermissionsExt as _;
    let closed = TempDir::new("copies-silent");
    let inside = closed.file("inside");
    fs::create_dir(&inside).unwrap();
    let allow =
        |mode| fs::set_permissions(closed.path(), fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    let lives = lifetime_on_disk(&inside);
    allow(0o700);
    assert_eq!(lives, Lifetime::Unknown);
}

/// Записка о пропаже не прочлась. Молчать об этом нельзя: пропала чья-то работа.
#[test]
fn an_unread_note_of_lost_work_is_counted() {
    let own = TempDir::new("copies-unread-lost");
    let places = SafePlaces::within(own.path());
    let lost = Lost {
        project: "Trip".to_owned(),
        why: "the disk is full".to_owned(),
        copy: None,
        marks: WorkMarks::none(),
    };
    let note = places.note_lost(&lost).unwrap();
    let whole = fs::read(&note).unwrap();
    fs::write(&note, &whole[..whole.len() / 2]).unwrap();
    let mut search = Search::begin(&places, &[], || ());
    assert!(search.in_time().is_empty());
    assert_eq!(search.unread(), std::slice::from_ref(&note));
    assert!(SafePlaces::forget_lost(&note, &lost).is_err());
    assert!(note.exists());
}

/// Испорченный ответ — как будто его и не было: спросят лишний раз, но не промолчат.
#[test]
fn a_damaged_answer_is_no_answer() {
    let own = TempDir::new("copies-damaged");
    let places = SafePlaces::within(own.path());
    let copy = places.keep_calmly(work(1, None)).unwrap();
    places.remembers(copy.work(), Decided::Settled);
    assert!(places.untold(&[]).is_empty());
    let folder = copy.path().parent().unwrap();
    let answers = fs::read_dir(folder).unwrap();
    let answers = answers.map(|entry| entry.unwrap().path());
    let answer = answers
        .filter(|path| path.to_str().unwrap().ends_with(".answer"))
        .collect::<Vec<_>>();
    let text = fs::read_to_string(&answer[0]).unwrap();
    assert!(!text.contains('/'), "в ответе назван путь: {text}");
    fs::write(&answer[0], "{").unwrap();
    assert_eq!(places.untold(&[]), [copy.path()]);
    // Не сказал бы он уже ничего, а уборке мешал бы всегда.
    assert!(!answer[0].exists());
}

/// Закрытая личная папка, проект рядом и временная папка, которая помнит, где он.
#[cfg(unix)]
struct Apart {
    own: TempDir,
    project: TempDir,
    shared: TempDir,
    places: SafePlaces,
}

#[cfg(unix)]
impl Apart {
    fn new(name: &str) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let [own, project, shared] =
            ["own", "project", "shared"].map(|part| TempDir::new(&format!("{name}-{part}")));
        fs::set_permissions(own.path(), fs::Permissions::from_mode(0o500)).unwrap();
        let places = SafePlaces::of(Some(own.path().to_owned()), [shared.path().to_owned()]);
        Self {
            places: places.that_live(Lifetime::Lasting),
            own,
            project,
            shared,
        }
    }

    /// Копия, которой хватило места только рядом с проектом.
    fn copy(&self) -> KeptCopy {
        let film = self.project.file("Trip.fcreator");
        fs::write(&film, "the project itself").unwrap();
        let copy = self.places.keep_calmly(work(1, Some(&film))).unwrap();
        assert!(copy.path().starts_with(self.project.path()));
        copy
    }

    /// Сколько папок помнят.
    fn remembered(&self) -> usize {
        let ours = fs::read_dir(self.shared.path()).unwrap();
        let ours = ours.map(|entry| entry.unwrap().path().join(FOLDER));
        let files = ours.flat_map(|ours| fs::read_dir(ours).unwrap());
        let names = files.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.ends_with(".folder")).count()
    }
}

/// О копии рядом с проектом помнят, пока она там. Диск вынули, и на месте папки пусто или ничего, — это не «копии нет»: вернётся он, и её предложат. Убрали саму копию — забывают и
/// папку.
#[cfg(unix)]
#[test]
fn a_folder_is_remembered_until_it_surely_has_no_copies() {
    let apart = Apart::new("copies-folders");
    let copy = apart.copy();
    assert_eq!(apart.remembered(), 1);
    assert_eq!(apart.places.untold(&[]), [copy.path()]);
    let away = apart.own.path().with_extension("away");
    fs::rename(apart.project.path(), &away).unwrap();
    assert!(apart.places.untold(&[]).is_empty());
    fs::create_dir(apart.project.path()).unwrap();
    assert!(apart.places.untold(&[]).is_empty());
    assert_eq!(apart.remembered(), 1, "диск вернётся");
    fs::remove_dir(apart.project.path()).unwrap();
    fs::rename(&away, apart.project.path()).unwrap();
    assert_eq!(apart.places.untold(&[]), [copy.path()]);
    assert_eq!(copy.remove(&|| true), TakenAway::Gone);
    assert!(apart.places.untold(&[]).is_empty());
    assert_eq!(apart.remembered(), 0);
}

/// Копия на месте, а прочесть её не вышло: закрыта или испорчена. «Копий здесь нет» это не значит, и папку помнят.
#[cfg(unix)]
#[test]
fn a_folder_with_an_unread_copy_is_not_forgotten() {
    use std::os::unix::fs::PermissionsExt as _;
    let apart = Apart::new("copies-unread");
    let copy = apart.copy();
    copy.let_go();
    let allow = |mode| fs::set_permissions(copy.path(), fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    assert!(apart.places.untold(&[]).is_empty());
    assert_eq!(apart.remembered(), 1, "закрытую копию забыли");
    allow(0o600);
    assert_eq!(apart.places.untold(&[]), [copy.path()]);
    let whole = fs::read(copy.path()).unwrap();
    fs::write(copy.path(), &whole[..40]).unwrap();
    assert!(apart.places.untold(&[]).is_empty());
    assert_eq!(apart.remembered(), 1, "испорченную копию забыли");
    assert!(copy.path().exists());
}

/// Место под копию заняли, а сама она ещё не легла. Это не «не прочлось»: работы там нет, и говорить человеку не о чем. И папку из-за такого места не помнят вечно.
#[cfg(unix)]
#[test]
fn a_place_taken_for_a_copy_is_not_an_unread_one() {
    let apart = Apart::new("copies-blank");
    let copy = apart.copy();
    fs::write(copy.path(), "").unwrap();
    let mut search = Search::begin(&apart.places, &[], || ());
    assert!(search.in_time().is_empty());
    assert!(search.unread().is_empty(), "{:?}", search.unread());
    assert!(apart.places.untold(&[]).is_empty());
    assert_eq!(apart.remembered(), 0);
}

/// Тот, кто смотрел место, упал посреди него. Поиск кончается, но «копий здесь нет» из этого не следует: место называют среди непрочитанных.
#[test]
fn a_place_whose_look_fell_is_not_an_empty_one() {
    let own = TempDir::new("copies-fallen");
    let falls = |step: Step, _: &Path| match step {
        Step::Search => std::panic::resume_unwind(Box::new("осмотр упал")),
        _ => Ok(()),
    };
    let places = SafePlaces::within(own.path()).on_disk(|| Duration::MAX, falls);
    let mut search = Search::begin(&places, &[], || ());
    assert!(search.waits(Duration::from_secs(60)).is_empty());
    assert!(search.is_over());
    assert_eq!(search.unread(), [own.file(FOLDER)]);
}

/// Запись о папке испорчена: какая это была папка и что в ней лежит, неизвестно. Об этом говорят, и запись не трогают.
#[cfg(unix)]
#[test]
fn an_unread_record_of_a_folder_is_counted() {
    let apart = Apart::new("copies-unread-folder");
    let _copy = apart.copy();
    let ours = fs::read_dir(apart.shared.path()).unwrap();
    let ours = ours.map(|entry| entry.unwrap().path().join(FOLDER));
    let files = ours.flat_map(|ours| fs::read_dir(ours).unwrap());
    let mut files = files.map(|entry| entry.unwrap().path());
    let is_record = |path: &PathBuf| path.to_str().unwrap().ends_with(".folder");
    let record = files.find(is_record).unwrap();
    fs::write(&record, "{").unwrap();
    let mut search = Search::begin(&apart.places, &[], || ());
    assert!(search.in_time().is_empty());
    assert_eq!(search.unread(), [record]);
    assert_eq!(apart.remembered(), 1);
}

/// Копию показали человеку в папке, и распоряжается ею он. Потом отказались и от более новой работы, а первый ответ не читается. Срок вышел, но убирать нельзя: что в том ответе,
/// неизвестно.
#[cfg(unix)]
#[test]
fn an_unread_answer_stops_the_sweeping() {
    use std::os::unix::fs::PermissionsExt as _;
    let own = TempDir::new("copies-unread-answer");
    let places = SafePlaces::within(own.path());
    let copy = places.keep_calmly(work(1, None)).unwrap();
    copy.let_go();
    places.remembers(copy.work(), Decided::Shown);
    let entries = fs::read_dir(own.file(FOLDER)).unwrap();
    let mut entries = entries.map(|entry| entry.unwrap().path());
    let shown = entries.find(|path| path.to_str().unwrap().ends_with(".answer"));
    let shown = shown.unwrap();
    let opening = copy.work().own().unwrap().opening;
    let newer = WorkMarks::none().continued(WorkMark::whole(opening));
    places.remembers(&newer, Decided::Settled);
    fs::set_permissions(&shown, fs::Permissions::from_mode(0o000)).unwrap();
    for days in [40, 50, 60] {
        let keeps = KeepsDiscarded {
            for_at_least: Duration::from_secs(30 * 86_400),
            then_waits: Duration::from_secs(86_400),
        };
        let later = Duration::from_secs(days * 86_400);
        let next = places.clone().keeping_discarded(keeps);
        next.at(move || SystemTime::now() + later).untold(&[]);
        assert!(copy.path().exists(), "убрали, не зная ответа");
    }
    fs::set_permissions(&shown, fs::Permissions::from_mode(0o600)).unwrap();
}

/// Две программы сразу: одна решила, что копий в папке нет, и забывает её, а другая кладёт туда копию. Чем бы они ни разминулись, папку помнят.
#[cfg(unix)]
#[test]
fn a_folder_is_not_forgotten_while_a_copy_lands_in_it() {
    let apart = Apart::new("copies-race");
    for _ in 0..30 {
        let first = apart.copy();
        assert_eq!(first.remove(&|| true), TakenAway::Gone);
        let landed = std::thread::scope(|scope| {
            scope.spawn(|| apart.places.untold(&[]));
            apart.copy()
        });
        assert_eq!(apart.places.untold(&[]), [landed.path()]);
        assert_eq!(landed.remove(&|| true), TakenAway::Gone);
    }
}

/// Отказ живёт отдельно от копии: папка проекта закрыта, а решение уже есть. Копии не стало — не нужно и оно.
#[cfg(unix)]
#[test]
fn a_spare_answer_goes_with_its_copy() {
    let apart = Apart::new("copies-answers");
    let copy = apart.copy();
    apart.places.remembers(copy.work(), Decided::Settled);
    copy.let_go();
    assert!(apart.places.untold(&[]).is_empty());
    assert!(apart.places.is_answered(copy.work()));
    assert_eq!(copy.remove(&|| true), TakenAway::Gone);
    apart.places.untold(&[]);
    assert!(!apart.places.is_answered(copy.work()));
}

/// Копию оставила прежняя сборка: всё о ней сказано в записке рядом. Её предлагают, открывают как спасённую работу, а отказ из записки помнят и дальше.
#[test]
fn a_copy_with_an_old_note_is_still_a_copy() {
    for (is_told, is_discarded) in [(false, false), (true, false), (true, true)] {
        let own = TempDir::new("copies-old-note");
        let places = SafePlaces::within(own.path());
        let copies = own.file(FOLDER);
        fs::create_dir(&copies).unwrap();
        let path = copies.join("Trip.fcreator");
        let film = work(3, None).project.document;
        let saved = save_document(&film, &path, &AtomicProjectWriter::new()).unwrap();
        let note = serde_json::json!({
            "former": "/films/Trip.fcreator",
            "is_told": is_told,
            "print": saved.print,
            "is_discarded": is_discarded,
        });
        let beside = copies.join(".Trip.fcreator.note");
        fs::write(&beside, serde_json::to_vec(&note).unwrap()).unwrap();
        let offered = places.untold(&[]);
        match is_told {
            false => assert_eq!(offered, [&*path]),
            true => assert!(offered.is_empty()),
        }
        let copy = opened(&path);
        assert_eq!(copy.former(), Some(Path::new("/films/Trip.fcreator")));
        assert_eq!(places.is_answered(copy.work()), is_discarded);
        assert_eq!(copy.remove(&|| true), TakenAway::Gone);
        assert!(!beside.exists(), "записка уходит вместе с копией");
    }
}

/// Запуск рядом с большими копиями не читает их целиком: сколько бы копия ни весила, хватает первых строк.
#[test]
fn big_copies_do_not_slow_the_start() {
    let own = TempDir::new("copies-big");
    let places = SafePlaces::within(own.path());
    let copies: Vec<_> = (1..=10)
        .map(|markers| {
            let copy = places.keep_calmly(work(markers, None)).unwrap();
            copy.let_go();
            copy.path().to_owned()
        })
        .collect();
    // Всё, что дальше начала, прочесть нельзя: там не проект, а сто мегабайт пустоты.
    for copy in &copies {
        let text = fs::read_to_string(copy).unwrap();
        let head = &text[..text.find("\"project\"").unwrap() + 12];
        fs::write(copy, head).unwrap();
        let file = File::options().write(true).open(copy).unwrap();
        file.set_len(100 << 20).unwrap();
    }
    let began = std::time::Instant::now();
    let found = Search::begin(&places, &[], || ()).in_time();
    println!("десять копий по 100 МБ: {:?}", began.elapsed());
    assert_eq!(found.copies.len(), 10);
    places.wait_until_tidied();
}
