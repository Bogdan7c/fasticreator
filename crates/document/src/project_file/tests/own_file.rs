//! У открытого файла один пишущий, и чужой работы он не затирает: замок и сверка на настоящем диске.
use crate::{
    model::{fixtures::FixtureId, project::Project, time::Time},
    project_file::{
        AtomicProjectWriter, Consent, CounterError, FilePrint, FileTrouble, Locks, NotStored, Over,
        OwnFile, PreparedFile, ProjectRecord, ProjectWriter, Removal, SavedVariant, Variants,
        WriteError, encode, load_document, save_document,
    },
    test_support::{TempDir, fixture_project},
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const WRITER: AtomicProjectWriter = AtomicProjectWriter::new();

/// Проект с таким числом меток.
fn film(markers: u32) -> Project {
    let mut project = fixture_project(FixtureId::MixedMedia);
    for second in 1..=markers {
        let at = Time::try_from_secs_f64(second.into()).unwrap();
        project.add_marker(at).unwrap();
    }
    project
}

fn prepared(project: &Project) -> PreparedFile {
    PreparedFile::of(project).unwrap()
}

fn written(folder: &TempDir, project: &Project) -> PathBuf {
    let path = folder.file("film.fcreator");
    save_document(project, &path, &WRITER).unwrap();
    path
}

fn opened(path: &Path) -> OwnFile {
    OwnFile::read(path, &Locks::default()).unwrap().1
}

/// Место, куда пишет ещё одна программа.
fn place(path: &Path) -> OwnFile {
    OwnFile::at(path, &Locks::default())
}

fn save(file: &OwnFile, project: &Project) -> Result<(), NotStored> {
    let saved = file.save(&prepared(project), Consent::OwnWork, &WRITER);
    saved.map(drop)
}

fn is_changed(refused: Result<(), NotStored>) -> bool {
    let trouble = refused.unwrap_err().trouble();
    matches!(trouble, Some(FileTrouble::ChangedOutside { .. }))
}

/// То, что лежит в файле, когда о нём спросили.
fn asked_about(file: &OwnFile) -> FilePrint {
    let Some(FileTrouble::ChangedOutside { found }) = file.trouble() else {
        panic!("спрашивать не о чем");
    };
    found
}

/// Записывает поверх чужого: согласие дали на `seen`.
fn replace(file: &OwnFile, project: &Project, seen: FilePrint) -> Result<(), NotStored> {
    let saved = file.save(&prepared(project), Consent::Seen(seen), &WRITER);
    saved.map(drop)
}

fn markers_in(path: &Path) -> usize {
    load_document(path).unwrap().document.markers().len()
}

#[test]
fn work_of_another_program_is_never_written_over() {
    let folder = TempDir::new("own-file-foreign");
    let path = written(&folder, &film(0));
    let file = opened(&path);
    save(&file, &film(1)).unwrap();
    save(&file, &film(2)).unwrap();
    assert_eq!(markers_in(&path), 2, "свои записи друг другу не помеха");

    fs::write(&path, "someone's work").unwrap();
    for _ in 0..2 {
        assert!(is_changed(save(&file, &film(3))));
        let found = FilePrint::of(b"someone's work");
        assert_eq!(file.trouble(), Some(FileTrouble::ChangedOutside { found }));
        assert_eq!(fs::read(&path).unwrap(), b"someone's work");
    }
    assert_eq!(
        folder.entries(),
        [".film.fcreator.lock", "film.fcreator"],
        "временных файлов не осталось"
    );
    // Чужое убрали и вернули как было: беда прошла сама.
    fs::write(&path, encode(&film(2)).unwrap()).unwrap();
    assert_eq!(file.look_again(), None);
    save(&file, &film(3)).unwrap();
    assert_eq!(markers_in(&path), 3);
}

/// Чужая запись того же размера, и время у неё прежнее: так бывает после копирования и в облачной папке.
#[test]
fn a_change_of_the_same_size_and_time_is_seen() {
    let folder = TempDir::new("own-file-same-size");
    let path = written(&folder, &film(1));
    let file = opened(&path);
    let before = fs::metadata(&path).unwrap();
    let mut foreign = fs::read(&path).unwrap();
    let digit = foreign.iter().rposition(u8::is_ascii_digit).unwrap();
    foreign[digit] = if foreign[digit] == b'1' { b'2' } else { b'1' };
    fs::write(&path, &foreign).unwrap();
    let handle = fs::File::options().write(true).open(&path).unwrap();
    handle.set_modified(before.modified().unwrap()).unwrap();
    let after = fs::metadata(&path).unwrap();
    assert_eq!(
        (after.len(), after.modified().unwrap()),
        (before.len(), before.modified().unwrap())
    );
    assert!(is_changed(save(&file, &film(2))));
    assert_eq!(fs::read(&path).unwrap(), foreign);
}

/// Файл заменили точно таким же: ничьей работы в нём нет, и спрашивать не о чем.
#[test]
fn the_same_content_under_a_new_file_is_not_a_change() {
    let folder = TempDir::new("own-file-same-content");
    let path = written(&folder, &film(1));
    let file = opened(&path);
    let copy = folder.file("copy");
    fs::copy(&path, &copy).unwrap();
    fs::rename(&copy, &path).unwrap();
    save(&file, &film(2)).unwrap();
    assert_eq!(markers_in(&path), 2);
}

/// Файл убрали. Затирать некого, а работа без файла осталась бы в одной памяти: его пишут заново.
#[test]
fn a_file_that_is_gone_is_written_again() {
    let folder = TempDir::new("own-file-gone");
    let path = written(&folder, &film(0));
    let file = opened(&path);
    fs::remove_file(&path).unwrap();
    save(&file, &film(1)).unwrap();
    assert_eq!(markers_in(&path), 1);
}

/// Исчезла вся папка: заводить её за человека не станут, и это уже беда с диском. Windows убрать папку с открытым проектом не даёт.
#[cfg(unix)]
#[test]
fn a_folder_that_is_gone_is_a_failure_to_write() {
    let folder = TempDir::new("own-file-no-folder");
    let path = written(&folder, &film(0));
    let file = opened(&path);
    fs::remove_dir_all(folder.path()).unwrap();
    let lost = save(&file, &film(2)).unwrap_err();
    assert!(matches!(lost, NotStored::File(WriteError::Write { .. })));
    assert!(!folder.path().exists());
}

/// Человек согласился заменить ту запись, о которой ему сказали. Пока он решал, файл изменился ещё раз — это уже другая.
#[test]
fn consent_covers_only_the_version_it_was_given_for() {
    let folder = TempDir::new("own-file-consent");
    let path = written(&folder, &film(0));
    let file = opened(&path);
    fs::write(&path, "first").unwrap();
    assert!(is_changed(save(&file, &film(1))));
    let first = FilePrint::of(b"first");
    fs::write(&path, "second").unwrap();
    // Мы сами на файл уже взглянули, а человек — ещё нет: согласие он даёт на то, что видел.
    assert!(file.look_again().is_some());
    assert!(is_changed(replace(&file, &film(1), first)));
    assert_eq!(fs::read(&path).unwrap(), b"second");
    replace(&file, &film(1), asked_about(&file)).unwrap();
    assert_eq!(markers_in(&path), 1);
}

/// Согласие заменить чужое — на одну попытку. Диск отказал — чужая работа своей не стала, и следующая запись её не затирает.
#[test]
fn consent_is_spent_by_a_failed_write() {
    /// Диск полон.
    struct Full;
    impl ProjectWriter for Full {
        fn write(&self, path: &Path, _: &[u8], _: Over) -> Result<SystemTime, WriteError> {
            Err(WriteError::Write {
                path: path.to_owned(),
                kind: std::io::ErrorKind::StorageFull,
            })
        }
    }
    let folder = TempDir::new("own-file-consent-spent");
    let path = written(&folder, &film(0));
    let file = opened(&path);
    fs::write(&path, "theirs").unwrap();
    assert!(is_changed(save(&file, &film(1))));
    let consent = Consent::Seen(asked_about(&file));
    let failed = file.save(&prepared(&film(1)), consent, &Full);
    assert!(matches!(
        failed,
        Err(NotStored::File(WriteError::Write { .. }))
    ));
    assert!(is_changed(save(&file, &film(1))));
    assert_eq!(fs::read(&path).unwrap(), b"theirs");
}

#[test]
fn the_second_writes_only_after_the_first_leaves_and_changed_nothing() {
    for first_saves in [false, true] {
        let folder = TempDir::new("own-file-two");
        let path = written(&folder, &film(0));
        let first = opened(&path);
        let second = opened(&path);
        assert_eq!(second.trouble(), Some(FileTrouble::OpenElsewhere));
        assert_eq!(save(&second, &film(5)), Err(NotStored::OpenElsewhere));
        assert_eq!(second.look_again(), Some(FileTrouble::OpenElsewhere));
        if first_saves {
            save(&first, &film(1)).unwrap();
        }
        drop(first);
        if first_saves {
            assert!(is_changed(save(&second, &film(5))));
            assert_eq!(markers_in(&path), 1);
        } else {
            assert_eq!(second.look_again(), None);
            save(&second, &film(5)).unwrap();
            assert_eq!(markers_in(&path), 5);
        }
        drop(second);
        assert_eq!(folder.entries(), ["film.fcreator"]);
    }
}

/// Место свободно, и на него в один миг кладут проекты двое, кто о замках друг друга не знает. Ляжет один, а второй услышит, что занято, и
/// первого не затрёт.
#[test]
fn a_free_place_goes_to_one_of_two() {
    let folder = TempDir::new("own-file-race");
    for round in 0..200 {
        let path = folder.file(&format!("film {round}.fcreator"));
        let start = std::sync::Barrier::new(2);
        let put = |bytes: &'static [u8]| {
            start.wait();
            WRITER.write(&path, bytes, Over::Nothing)
        };
        let done = std::thread::scope(|scope| {
            let other = scope.spawn(|| put(b"one"));
            [put(b"two"), other.join().unwrap()]
        });
        let taken = |done: &Result<_, _>| matches!(done, Err(WriteError::PlaceTaken { .. }));
        let left = fs::read(&path).unwrap();
        match &done {
            [Ok(_), lost] if taken(lost) => assert_eq!(left, b"two"),
            [lost, Ok(_)] if taken(lost) => assert_eq!(left, b"one"),
            both => panic!("круг {round}: {both:?}"),
        }
    }
}

/// Программа открывает заново файл, который сама и держит. Себе она не чужая.
#[test]
fn a_program_is_not_a_stranger_to_itself() {
    let folder = TempDir::new("own-file-again");
    let path = written(&folder, &film(0));
    let locks = Locks::default();
    let (_, former) = OwnFile::read(&path, &locks).unwrap();
    let (_, again) = OwnFile::read(&path, &locks).unwrap();
    former.let_go();
    drop(former);
    assert_eq!(again.trouble(), None);
    assert_eq!(
        opened(&path).trouble(),
        Some(FileTrouble::OpenElsewhere),
        "замок остался"
    );
    save(&again, &film(1)).unwrap();
}

#[test]
fn a_free_place_is_not_taken_from_anyone() {
    let folder = TempDir::new("own-file-free");
    let path = folder.file("new.fcreator");
    let file = place(&path);
    let put = |consent| file.save(&prepared(&film(1)), consent, &WRITER);
    fs::write(&path, "someone's work").unwrap();
    let refused = put(Consent::FreePlace).unwrap_err();
    assert!(matches!(
        refused,
        NotStored::File(WriteError::PlaceTaken { .. })
    ));
    assert_eq!(fs::read(&path).unwrap(), b"someone's work");
    put(Consent::Seen(FilePrint::of(b"someone's work"))).unwrap();
    assert_eq!(markers_in(&path), 1);
    // Занятое другим окном не отдадут и с согласия.
    drop(file);
    let elsewhere = opened(&path);
    let seen = FilePrint::on_disk(&path).unwrap().unwrap();
    let taken = place(&path).save(&prepared(&film(2)), Consent::Seen(seen), &WRITER);
    assert_eq!(taken, Err(NotStored::OpenElsewhere));
    drop(elsewhere);
}

/// Проект открыли по ссылке. Пишут в сам файл, а ссылка остаётся ссылкой; и под обоими именами это один и тот же проект.
#[cfg(unix)]
#[test]
fn a_symbolic_link_leads_to_the_file_itself() {
    let folder = TempDir::new("own-file-symlink");
    let path = written(&folder, &film(0));
    fs::create_dir(folder.file("desk")).unwrap();
    let link = folder.file("desk/shortcut.fcreator");
    std::os::unix::fs::symlink("../film.fcreator", &link).unwrap();
    let file = opened(&link);
    assert!(file.is_at(&path) && file.is_at(&link));
    assert_eq!(
        opened(&path).trouble(),
        Some(FileTrouble::OpenElsewhere),
        "по имени самого файла он тоже занят"
    );
    save(&file, &film(1)).unwrap();
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!((markers_in(&path), markers_in(&link)), (1, 1));
}

/// Жёсткие ссылки — два имени одного содержимого, и главного среди них нет. Первая же запись их разводит, как и у любой программы,
/// которая заменяет файл целиком. Дальше у каждого имени своя работа, и ни одна не пропадает.
#[cfg(unix)]
#[test]
fn hard_links_part_and_nobody_loses_work() {
    let folder = TempDir::new("own-file-hard-link");
    let path = written(&folder, &film(0));
    let twin = folder.file("twin.fcreator");
    fs::hard_link(&path, &twin).unwrap();
    let (first, second) = (opened(&path), opened(&twin));
    save(&first, &film(1)).unwrap();
    assert_eq!((markers_in(&path), markers_in(&twin)), (1, 0));
    save(&second, &film(2)).unwrap();
    save(&first, &film(3)).unwrap();
    assert_eq!((markers_in(&path), markers_in(&twin)), (3, 2));
}

/// В папке только для чтения замка не поставить. Проект открывается, отказ в записи честный, а когда писать разрешили, пишет он как
/// обычно и чужого не трогает.
#[cfg(unix)]
#[test]
fn a_read_only_folder_opens_and_is_guarded_by_the_print() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("own-file-read-only");
    let path = written(&folder, &film(0));
    let allow = |mode| fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode));
    allow(0o500).unwrap();
    let file = opened(&path);
    assert_eq!(file.trouble(), None);
    let refused = save(&file, &film(1)).unwrap_err();
    assert!(
        matches!(
            refused,
            NotStored::File(WriteError::Write {
                kind: std::io::ErrorKind::PermissionDenied,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(markers_in(&path), 0);
    allow(0o700).unwrap();
    fs::write(&path, "someone's work").unwrap();
    assert!(is_changed(save(&file, &film(1))));
    assert_eq!(fs::read(&path).unwrap(), b"someone's work");
}

/// Ждёт, пока эта программа откроет файл для чтения. Больше его здесь никто не открывает.
#[cfg(target_os = "linux")]
fn wait_until_it_is_read(path: &Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let is_open = || {
        let files = fs::read_dir("/proc/self/fd").unwrap();
        let mut leads = files.filter_map(|file| fs::read_link(file.ok()?.path()).ok());
        leads.any(|lead| lead == path)
    };
    while !is_open() {
        assert!(std::time::Instant::now() < until, "файл так и не открыли");
    }
}

/// Проект большой, и сверка длится. Пока его дочитывают, облачная папка кладёт на его место чужую версию. Прочли мы прежнюю, и она
/// своя, но заменять-то пришлось бы уже чужую.
#[cfg(target_os = "linux")]
#[test]
fn a_file_replaced_while_it_is_being_checked_survives() {
    use crate::project_file::{Over, ProjectWriter as _};
    let folder = TempDir::new("own-file-replaced");
    let path = folder.path().canonicalize().unwrap().join("film.fcreator");
    let (ours, theirs) = (vec![b'a'; 64 << 20], folder.file("theirs"));
    fs::write(&path, &ours).unwrap();
    fs::write(&theirs, "someone's work").unwrap();
    let known = Over::Known(FilePrint::of(&ours));
    let refused = std::thread::scope(|scope| {
        let writing = scope.spawn(|| WRITER.write(&path, b"mine", known));
        wait_until_it_is_read(&path);
        fs::rename(&theirs, &path).unwrap();
        writing.join().unwrap()
    });
    assert_eq!(fs::read(&path).unwrap(), b"someone's work");
    assert!(
        matches!(refused, Err(WriteError::Changed { .. })),
        "{refused:?}"
    );
}

/// Ждёт, пока прочтут начало файла. Спрашивает о нём систему: к этому мигу его уже открыли, приметы его сняты, а дочитывать ещё много.
#[cfg(target_os = "linux")]
fn wait_until_its_start_is_read(path: &Path) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let is_read = || {
        let files = fs::read_dir("/proc/self/fd").unwrap().flatten();
        let mut own =
            files.filter(|file| fs::read_link(file.path()).is_ok_and(|lead| lead == path));
        own.any(|file| {
            let about = Path::new("/proc/self/fdinfo").join(file.file_name());
            let about = fs::read_to_string(about).unwrap_or_default();
            let read = about.lines().find_map(|line| line.strip_prefix("pos:"));
            read.and_then(|read| read.trim().parse::<u64>().ok()) > Some(1 << 20)
        })
    };
    while !is_read() {
        assert!(std::time::Instant::now() < until, "файл так и не читали");
    }
}

/// То же о копии, которая больше не нужна: её сверили и убирают, а под её именем тем временем лежит уже чужая работа.
#[cfg(target_os = "linux")]
#[test]
fn a_file_replaced_while_its_removal_is_being_checked_survives() {
    use crate::model::{
        project::{ClipSpec, TrackKind},
        time::TimeRange,
    };
    let folder = TempDir::new("own-file-removed");
    let path = folder.path().canonicalize().unwrap().join("film.fcreator");
    let theirs = folder.file("theirs");
    fs::write(&theirs, "someone's work").unwrap();
    // Длинный титр — большой файл: сверка длится, и подмена успевает посреди неё.
    let mut long = film(0);
    let track = long.add_track(TrackKind::Text, "Long");
    let range = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let title = ClipSpec::text("title", &"a".repeat(48 << 20), range);
    long.add_clip(track, title).unwrap();
    let file = place(&path);
    save(&file, &long).unwrap();
    let removed = std::thread::scope(|scope| {
        let removing = scope.spawn(|| file.remove());
        wait_until_its_start_is_read(&path);
        fs::rename(&theirs, &path).unwrap();
        removing.join().unwrap()
    });
    assert_eq!(fs::read(&path).unwrap(), b"someone's work");
    assert_eq!(removed, Removal::NotOurs);
}

/// В общей папке замок оставил другой пользователь, и прочесть его нам не дают. Держит ли он кого-нибудь, не узнать — значит, писать
/// нельзя, и сказано об этом честно.
#[cfg(unix)]
#[test]
fn a_lock_of_another_user_is_respected() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = TempDir::new("own-file-other-user");
    let path = written(&folder, &film(0));
    let lock = folder.file(".film.fcreator.lock");
    fs::write(&lock, "").unwrap();
    fs::set_permissions(&lock, fs::Permissions::from_mode(0o000)).unwrap();
    let file = opened(&path);
    assert!(save(&file, &film(1)).is_err());
    assert_eq!(markers_in(&path), 0);
    assert_eq!(file.trouble(), Some(FileTrouble::LockUnreadable));
    fs::remove_file(&lock).unwrap();
    assert_eq!(file.look_again(), None);
    save(&file, &film(1)).unwrap();
}

/// Дописывали один счёт номеров, а проект тем временем убрали. Ради счёта его не воскрешают.
#[test]
fn a_counter_does_not_bring_a_removed_file_back() {
    use crate::project_file::{InFile, Over, ProjectWriter, raise_counter};
    /// Файл убирают, когда его уже прочли, но ещё не заменили.
    struct RemovedMeanwhile;
    impl ProjectWriter for RemovedMeanwhile {
        fn write(
            &self,
            path: &Path,
            bytes: &[u8],
            over: Over,
        ) -> Result<std::time::SystemTime, WriteError> {
            fs::remove_file(path).unwrap();
            WRITER.write(path, bytes, over)
        }
    }
    let folder = TempDir::new("own-file-counter-gone");
    let path = written(&folder, &film(0));
    let loaded = load_document(&path).unwrap();
    let known = InFile {
        document: &loaded.document,
        print: loaded.print,
    };
    let reached = loaded.document.free_number() + 5;
    let raised = raise_counter(&path, (known, reached), &RemovedMeanwhile);
    assert!(raised.is_err());
    assert!(!path.exists());
}

/// Другая программа поправила одну рабочую ветку, а главную не тронула. Дописанный счёт номеров не делает её файл нашим: следующее
/// сохранение ветку не затирает.
#[test]
fn a_counter_does_not_adopt_a_foreign_variant() {
    let folder = TempDir::new("own-file-counter-variant");
    let (main, path) = (film(0), folder.file("film.fcreator"));
    let put = |markers| {
        let variants = Variants {
            shown: 2,
            next: 3,
            list: vec![SavedVariant {
                id: 2,
                name: "Bright".to_owned(),
                parent: 1,
                made_by: None,
                base: main.clone(),
                document: film(markers),
            }],
        };
        let record = ProjectRecord::from(&main).with_variants(&variants);
        save_document(record, &path, &WRITER).unwrap();
    };
    put(1);
    let file = opened(&path);
    let reached = main.free_number() + 5;
    file.count((&main, reached), &WRITER).unwrap();
    put(2);
    let theirs = fs::read(&path).unwrap();
    let refused = file.count((&main, reached + 5), &WRITER);
    assert_eq!(refused, Err(NotStored::Counter(CounterError::Changed)));
    assert!(is_changed(save(&file, &main)));
    assert_eq!(fs::read(&path).unwrap(), theirs);
}

/// Запись в только что заведённый файл сорвалась. Пустой он и остался — его убирают, а положили туда что-то или открыли его — уже нет.
#[test]
fn only_a_blank_nobody_took_is_removed() {
    let folder = TempDir::new("own-file-blank");
    let path = folder.file("film.fcreator");
    fs::write(&path, "").unwrap();
    let ours = place(&path);
    let neighbour = place(&path);
    let seen = Consent::Seen(FilePrint::of(&[]));
    neighbour.save(&prepared(&film(1)), seen, &WRITER).unwrap();
    assert_eq!(ours.remove_blank(), Removal::NotOurs, "в нём проект");
    fs::write(&path, "").unwrap();
    assert_eq!(ours.remove_blank(), Removal::NotOurs, "его держат");
    drop(neighbour);
    assert!(path.exists());
    assert_eq!(ours.remove_blank(), Removal::Removed);
    assert_eq!(ours.remove_blank(), Removal::NotOurs, "нечего убирать");
    assert!(folder.entries().is_empty(), "{:?}", folder.entries());
}

/// Файл держат, и та же программа открыла его ещё раз: замок у них общий. Прочитанное вот-вот станет чьим-то проектом, и убирать его уже
/// нельзя. Раздумали — можно.
#[test]
fn a_file_opened_again_here_is_not_removed() {
    let folder = TempDir::new("own-file-again");
    let path = folder.file("film.fcreator");
    save_document(&film(1), &path, &WRITER).unwrap();
    let locks = Locks::default();
    let (_, ours) = OwnFile::read(&path, &locks).unwrap();
    let (_, again) = OwnFile::read(&path, &locks).unwrap();
    assert_eq!(ours.remove(), Removal::NotOurs);
    assert!(path.exists());
    assert_eq!(again.trouble(), None);
    assert!(again.is_as_we_left());
    drop(again);
    assert_eq!(ours.remove(), Removal::Removed);
}

/// Убирают только своё: то самое, что оставили, и пока его никто не открыл.
#[test]
fn only_our_own_untouched_file_is_removed() {
    let folder = TempDir::new("own-file-remove");
    let path = written(&folder, &film(0));
    let ours = opened(&path);
    save(&ours, &film(1)).unwrap();
    ours.let_go();
    let reader = opened(&path);
    assert_eq!(ours.remove(), Removal::NotOurs, "его открыли");
    assert!(path.exists());
    save(&reader, &film(2)).unwrap();
    drop(reader);
    assert_eq!(ours.remove(), Removal::NotOurs, "его поправили");
    assert_eq!(markers_in(&path), 2);
    let ours = opened(&path);
    assert_eq!(ours.remove(), Removal::Removed);
    assert!(folder.entries().is_empty(), "{:?}", folder.entries());
    // В своём же файле может лежать и то, чего мы никогда не видели.
    fs::write(&path, "someone's work").unwrap();
    assert_eq!(place(&path).remove(), Removal::NotOurs);
    assert!(path.exists());
}
