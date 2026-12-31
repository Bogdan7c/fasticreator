//! Рекордер стирает только своё: чужой файл в его папке цел, как бы он ни назывался, а по ссылке и в канал рекордер не ходит.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FAILED, FOLDER, FakeStorages, PATIENCE, Stand, files_of, on_disk, quiet, stand, stand_on,
    wait_until, write_steps,
};
use recorder::{
    Cancel, Choice, Draft, Evidence, ExportError, Fact, Folders, Missing, Offer, Period, PieceKind,
    Settings, Size,
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, SystemTime},
};

const QUOTA: u64 = 256 << 10;
const YEAR: Duration = Duration::from_secs(365 * 24 * 3600);
const DIARY: &[u8] = b"Dear diary, this is not a journal of any program.";

fn small() -> Settings {
    let mut settings = on_disk();
    settings.disk.quota_bytes = QUOTA;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

fn pour(stand: &Stand, portions: u64) {
    let writer = stand.writer();
    for portion in 0..portions {
        write_steps(&writer, portion * 1000..(portion + 1) * 1000);
        stand.flight.flush(PATIENCE);
    }
}

/// Просит стереть всё и ждёт, пока сотрут: от своего остаётся один нынешний файл.
fn clear(stand: &Stand, strangers: usize) {
    assert!(stand.flight.clear_disk());
    stand.flight.flush(PATIENCE);
    wait_until("папка очищена", || {
        stand.storages.names(FOLDER).len() <= strangers + 1
    });
}

/// Чужие файлы названы точно как файлы журнала, один — даже как файл запуска. Ни квота, ни срок, ни уборка их не трогают, а в счёт
/// квоты они не идут.
#[test]
fn a_file_that_only_looks_like_a_journal_is_never_removed() {
    let storages = FakeStorages::default();
    let (now, long_ago) = (SystemTime::now(), SystemTime::now() - YEAR);
    let strangers = [
        ("backup.fcjournal", vec![7; 300 << 10]),
        ("00000000000001-1-1-000001.fcjournal", DIARY.to_vec()),
        ("00000000000002-1-1-000001.fcjournal", Vec::new()),
        ("00000000000003-1-1-000001.fckept", DIARY.to_vec()),
        ("notes.fcjournal", vec![9; 100 << 10]),
    ];
    for (name, content) in &strangers {
        // Свежий срок хранения не вышел: в счёте квоты он остался бы, если бы его туда взяли.
        let modified = if *name == "notes.fcjournal" {
            now
        } else {
            long_ago
        };
        storages.put(FOLDER, name, content.clone(), modified);
    }
    let stand = stand_on(small(), storages);
    pour(&stand, 1);
    let used = stand.flight.status().disk.used_bytes;
    assert!(used > 0 && used < 100 << 10, "чужое посчитано: {used}");
    pour(&stand, 40);
    let status = stand.flight.status().disk;
    assert!(status.removed_files > 0, "квота своё удаляла");
    assert!(status.used_bytes <= QUOTA && status.used_bytes > QUOTA / 2);
    clear(&stand, strangers.len());
    let left = files_of(&stand.storages, FOLDER);
    for (name, content) in &strangers {
        assert_eq!(left.get(*name), Some(content), "{name}");
    }
}

/// Копия журнала из отчёта подписана так же, как сам журнал, и рассказывает то же. Человек положил её в папку записи: хоть под своим
/// именем, хоть под именем файла запуска. Это его файл, а не наш. Свой файл, который он назвал по-своему, — тоже его.
#[test]
fn a_copy_of_the_journal_from_a_report_is_never_removed() {
    let reports = FakeStorages::default();
    let draft = draft_with(Arc::new(Quiet));
    let target = Path::new("incident");
    draft.export(target, &reports, &Cancel::new()).unwrap();
    let packed = files_of(&reports, "incident").into_iter();
    let mut packed = packed.filter(|(name, _)| name.ends_with(".fcjournal"));
    let (own_name, copy) = packed.next().expect("журнал в отчёте");
    assert!(copy.starts_with(b"FCREC\r\n\x1a"), "подпись та же");
    let recorded = stand(small());
    pour(&recorded, 1);
    let recorded = files_of(&recorded.storages, FOLDER).into_values();
    let recorded = recorded.max_by_key(Vec::len).unwrap();

    let storages = FakeStorages::default();
    let long_ago = SystemTime::now() - YEAR;
    let kept = [
        (&*own_name, copy.clone()),
        ("00000000000001-1-1-000001.fcjournal", copy),
        ("holiday-000001.fcjournal", recorded.clone()),
        ("2025-06-01-000001.fcjournal", recorded),
    ];
    for (name, content) in &kept {
        storages.put(FOLDER, name, content.clone(), long_ago);
    }
    let stand = stand_on(small(), storages);
    pour(&stand, 40);
    let status = stand.flight.status().disk;
    assert!(status.removed_files > 0, "квота своё удаляла");
    clear(&stand, kept.len());
    let left = files_of(&stand.storages, FOLDER);
    for (name, content) in &kept {
        assert_eq!(left.get(*name), Some(content), "{name}");
    }
}

/// Файл журнала давно учтён, а под его именем уже лежит чужое: на вере в прежний список его не стирают.
#[test]
fn a_file_that_became_a_strangers_one_is_left_alone() {
    let stand = stand(small());
    pour(&stand, 8);
    let names = stand.storages.names(FOLDER);
    assert!(names.len() > 1, "в первый файл уже не пишут");
    let oldest = names[0].clone();
    let now = SystemTime::now();
    stand.storages.put(FOLDER, &oldest, DIARY.to_vec(), now);
    pour(&stand, 40);
    clear(&stand, 1);
    let left = files_of(&stand.storages, FOLDER);
    assert_eq!(left.get(&oldest).map(Vec::as_slice), Some(DIARY));
}

/// Свежая папка на настоящем диске; за собой её убирает сама проверка.
struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let name = format!("recorder-{name}-{}", std::process::id());
        let place = std::env::temp_dir().join(name);
        fs::create_dir_all(&place).unwrap();
        Self(place)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Свидетельства, посреди записи которых в недописанный пакет кладут чужое, а потом запись срывается.
struct Intruder {
    /// Папка, рядом с которой лежит начатое.
    around: PathBuf,
    /// Где в итоге лежало начатое.
    found: Mutex<Option<PathBuf>>,
}

impl Evidence for Intruder {
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }

    fn offers(&self, _: Period) -> Vec<Offer> {
        vec![Offer {
            key: "document".to_owned(),
            kind: PieceKind::Document,
            title: "document".to_owned(),
            format: "JSON".to_owned(),
            extension: "json".to_owned(),
            sensitivity: Default::default(),
            size: Size::Unknown,
        }]
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, _: &str, _: &mut dyn Write, cancel: &Cancel) -> io::Result<()> {
        let mut around = fs::read_dir(&self.around)?;
        let own = around.find_map(|one| {
            let path = one.ok()?.path();
            path.extension()
                .is_some_and(|own| own == "unfinished")
                .then_some(path)
        });
        let own = own.expect("начатое лежит рядом с целью");
        fs::write(own.join("diary.txt"), DIARY)?;
        *self.found.lock().unwrap() = Some(own);
        cancel.cancel();
        Ok(())
    }
}

fn draft_with(evidence: Arc<dyn Evidence>) -> Draft {
    let stand = stand(quiet());
    let writer = stand.writer();
    write_steps(&writer, 0..20);
    writer.event(&FAILED).send();
    stand.flight.collect_now();
    let id = stand.flight.status().fragments[0].id;
    thread::sleep(Duration::from_millis(2));
    stand.flight.collect_now();
    let mut draft = stand.flight.draft(id, evidence).unwrap();
    let all: Vec<_> = draft.items().map(|item| item.id).collect();
    for id in all {
        draft.set_included(id, Choice::Include);
    }
    draft
}

/// Запись сорвалась, а в папке начатого уже лежит чужое. Убирают только записанное нами; папка с чужим остаётся, и о ней говорят.
#[test]
fn a_failed_package_takes_away_only_its_own_files() {
    let place = Place::new("package-intruder");
    let intruder = Arc::new(Intruder {
        around: place.0.clone(),
        found: Mutex::new(None),
    });
    let draft = draft_with(intruder.clone());
    let refused = draft.export(&place.0.join("incident"), &Folders, &Cancel::new());
    let left = intruder.found.lock().unwrap().clone().unwrap();
    assert_eq!(fs::read(left.join("diary.txt")).unwrap(), DIARY);
    let names = fs::read_dir(&left).unwrap().count();
    assert_eq!(names, 1, "своё убрано");
    let Err(ExportError::LeftBehind { path, because }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(path, left);
    assert!(matches!(*because, ExportError::Cancelled));
}

/// Имя начатого не угадать: оно не повторяется, а занятую папку пакет не берёт.
#[test]
fn an_unfinished_package_has_a_name_nobody_can_guess() {
    let names: Vec<PathBuf> = (0..2)
        .map(|number| {
            let place = Place::new(&format!("package-name-{number}"));
            let intruder = Arc::new(Intruder {
                around: place.0.clone(),
                found: Mutex::new(None),
            });
            let draft = draft_with(intruder.clone());
            let refused = draft.export(&place.0.join("incident"), &Folders, &Cancel::new());
            assert!(refused.is_err());
            let found = intruder.found.lock().unwrap().clone().unwrap();
            found.file_name().unwrap().into()
        })
        .collect();
    assert_ne!(names[0], names[1]);
    let random = names[0].to_str().unwrap().split('.').nth(1).unwrap();
    assert!(random.len() == 32 && random.bytes().all(|one| one.is_ascii_hexdigit()));

    let place = Place::new("package-taken");
    let taken = recorder::Storages::create_folder(&Folders, &place.0);
    assert_eq!(taken.err().unwrap().kind(), io::ErrorKind::AlreadyExists);
}

/// Пустая чужая папка на месте цели появилась, пока пакет писали: обычное переименование молча встало бы на её место.
#[test]
fn a_place_taken_midway_stays_with_whoever_took_it() {
    struct Occupant(PathBuf);
    impl Evidence for Occupant {
        fn facts(&self) -> Vec<Fact> {
            Vec::new()
        }
        fn offers(&self, period: Period) -> Vec<Offer> {
            let around = PathBuf::new();
            let found = Mutex::new(None);
            Intruder { around, found }.offers(period)
        }
        fn missing(&self) -> Vec<Missing> {
            Vec::new()
        }
        fn write(&self, _: &str, _: &mut dyn Write, _: &Cancel) -> io::Result<()> {
            fs::create_dir(&self.0)
        }
    }
    let place = Place::new("package-occupied");
    let target = place.0.join("incident");
    let draft = draft_with(Arc::new(Occupant(target.clone())));
    let refused = draft.export(&target, &Folders, &Cancel::new());
    assert!(
        matches!(refused, Err(ExportError::TargetIsTaken)),
        "{refused:?}"
    );
    assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&place.0).unwrap().count(), 1, "начатое убрано");
}

/// Свидетельств нет.
struct Quiet;

impl Evidence for Quiet {
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }
    fn offers(&self, _: Period) -> Vec<Offer> {
        Vec::new()
    }
    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }
    fn write(&self, _: &str, _: &mut dyn Write, _: &Cancel) -> io::Result<()> {
        Ok(())
    }
}

/// Ссылки и каналы: завести их проверка умеет только здесь.
#[cfg(unix)]
mod links_and_pipes {
    use super::*;
    use common::{WORKER, signals};
    use recorder::{FlightRecorder, OpenError, Package, Ports};
    use std::{os::unix::fs::symlink, process::Command, sync::mpsc};
    use trace::Recorder;

    fn on_real_disk(settings: Settings) -> (Recorder, FlightRecorder) {
        let journal = Recorder::new(settings.rings()).unwrap();
        let ports = Ports {
            storages: Arc::new(Folders),
            signals: signals(),
        };
        let (flight, _) = FlightRecorder::start(journal.clone(), settings, ports).unwrap();
        (journal, flight)
    }

    /// Делает дело не дольше срока: зависшая проверка должна упасть, а не висеть.
    fn in_time<Done: Send + 'static>(work: impl FnOnce() -> Done + Send + 'static) -> Done {
        let (done, waited) = mpsc::channel();
        thread::spawn(move || done.send(work()));
        waited.recv_timeout(PATIENCE).expect("встало навсегда")
    }

    fn pipe_at(path: &Path) {
        let made = Command::new("mkfifo").arg(path).status().unwrap();
        assert!(made.success(), "канал не завёлся");
    }

    /// Ссылка ведёт к настоящему журналу в чужой папке: подпись у него верная, но это не наш файл. Канал под именем журнала не держит.
    #[test]
    fn links_and_pipes_in_a_real_folder_are_not_touched() {
        let place = Place::new("strangers");
        let (elsewhere, folder) = (place.0.join("elsewhere"), place.0.join("journal"));
        fs::create_dir_all(&folder).unwrap();
        let mut settings = small();
        settings.disk.folder = Some(elsewhere.clone());
        let (journal, flight) = on_real_disk(settings.clone());
        write_steps(&journal.writer(&WORKER).unwrap(), 0..10);
        flight.stop();
        let files = fs::read_dir(&elsewhere).unwrap();
        let mut files = files.map(|file| file.unwrap().path());
        let treasure = files
            .find(|file| file.extension().is_some_and(|own| own == "fcjournal"))
            .unwrap();
        let before = fs::read(&treasure).unwrap();
        let link = folder.join("00000000000001-1-1-000001.fcjournal");
        symlink(&treasure, &link).unwrap();
        pipe_at(&folder.join("00000000000002-1-1-000001.fcjournal"));
        pipe_at(&folder.join("00000000000002-1-1-000001.fckept"));
        fs::create_dir(folder.join("00000000000003-1-1-000001.fcjournal")).unwrap();

        settings.disk.folder = Some(folder.clone());
        let state = in_time(move || {
            let (journal, flight) = on_real_disk(settings);
            let writer = journal.writer(&WORKER).unwrap();
            for portion in 0..40 {
                write_steps(&writer, portion * 1000..(portion + 1) * 1000);
                flight.flush(PATIENCE);
            }
            flight.clear_disk();
            write_steps(&writer, 0..1);
            flight.flush(PATIENCE);
            let status = flight.status().disk;
            flight.stop();
            status
        });
        assert!(state.removed_files > 0, "{state:?}");
        assert_eq!(state.last_failure, None);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&treasure).unwrap(), before);
        for name in [
            "00000000000002-1-1-000001.fcjournal",
            "00000000000002-1-1-000001.fckept",
            "00000000000003-1-1-000001.fcjournal",
        ] {
            assert!(fs::symlink_metadata(folder.join(name)).is_ok(), "{name}");
        }
    }

    /// Замок папки подменили ссылкой на личный файл или каналом: по ссылке его не открывают, на канале не стоят, а говорят об отказе.
    #[test]
    fn a_replaced_lock_is_refused_and_not_followed() {
        let place = Place::new("lock");
        let diary = place.0.join("diary.txt");
        fs::write(&diary, DIARY).unwrap();
        for name in ["link", "pipe"] {
            let folder = place.0.join(name);
            fs::create_dir(&folder).unwrap();
            let lock = folder.join("recorder.lock");
            if name == "link" {
                symlink(&diary, lock).unwrap();
            } else {
                pipe_at(&lock);
            }
            let mut settings = small();
            settings.disk.folder = Some(folder);
            let status = in_time(move || {
                let (journal, flight) = on_real_disk(settings);
                write_steps(&journal.writer(&WORKER).unwrap(), 0..10);
                flight.flush(PATIENCE);
                flight.status().disk
            });
            assert_eq!(status.state, recorder::DiskState::Failed, "{name}");
            assert_eq!(status.written_records, 0);
        }
        assert_eq!(fs::read(&diary).unwrap(), DIARY);
    }

    /// Вместо файлов чужого пакета — каналы без писателя: проверка отвечает, а не встаёт.
    #[test]
    fn a_package_made_of_pipes_and_links_does_not_hold_the_reader() {
        let place = Place::new("package-pipes");
        let folder = place.0.clone();
        pipe_at(&folder.join("seal.json"));
        let opened = in_time(move || Package::open(&Folders, &folder).map(drop));
        assert!(matches!(opened, Err(OpenError::Storage(_))), "{opened:?}");

        // Настоящий пакет, в котором один файл подменили ссылкой на такой же рядом, а другой — каналом.
        let draft = draft_with(Arc::new(Quiet));
        let target = place.0.join("incident");
        let exported = draft.export(&target, &Folders, &Cancel::new()).unwrap();
        let outside = place.0.join("outside");
        let [first, second] = [&exported.files[0].name, &exported.files[1].name];
        fs::rename(target.join(first), &outside).unwrap();
        symlink(&outside, target.join(first)).unwrap();
        fs::remove_file(target.join(second)).unwrap();
        pipe_at(&target.join(second));
        let check = in_time(move || Package::open(&Folders, &target).unwrap().check().unwrap());
        let damaged: Vec<&String> = check.damaged.iter().map(|own| &own.name).collect();
        assert_eq!(damaged, [first, second]);
    }
}
