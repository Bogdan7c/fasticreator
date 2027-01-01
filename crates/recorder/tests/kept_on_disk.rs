//! Закреплённое человеком лежит на диске рядом с записью: его не отнимают ни смена настроек, ни перезапуск программы, ни квота, ни
//! срок, ни уборка, пока он сам не разрешит забыть.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    FAILED, FOLDER, FakeStorages, PATIENCE, Stand, on_disk, read_session, stand, stand_on, steps,
    wait_until, write_steps,
};
use recorder::{DiskState, FragmentId, KeptBefore, Settings, Settled, TriggerKind, WhenFull};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use trace::Window;

const QUOTA: u64 = 256 << 10;
const AROUND: Window = Window {
    before: Duration::from_secs(60),
    after: Duration::ZERO,
};

fn small() -> Settings {
    let mut settings = on_disk();
    settings.disk.quota_bytes = QUOTA;
    settings.disk.segment_bytes = 64 << 10;
    settings.disk.block_bytes = 4 << 10;
    settings.disk.compression = 0;
    settings
}

fn pour(stand: &Stand, from: u64, portions: u64) -> u64 {
    let writer = stand.writer();
    for portion in 0..portions {
        write_steps(&writer, from + portion * 1000..from + (portion + 1) * 1000);
        stand.flight.flush(PATIENCE);
    }
    from + portions * 1000
}

/// Сколько первых шагов этого запуска ещё лежит на диске.
fn left_of(storages: &FakeStorages, session: &str, marked: u64) -> u64 {
    let names = storages.names(FOLDER);
    if !names.iter().any(|name| name.starts_with(session)) {
        return 0;
    }
    let (story, _) = read_session(storages, session);
    let steps = steps(&story).into_iter();
    steps.filter(|step| *step < marked).count() as u64
}

fn pins(storages: &FakeStorages) -> usize {
    let names = storages.names(FOLDER);
    names
        .iter()
        .filter(|name| name.ends_with(".fckept"))
        .count()
}

/// Запуск, который записал `marked` шагов, сберёг их рукой и кончился.
fn a_launch_that_kept_something(settings: Settings, storages: &FakeStorages) -> (String, u64) {
    let stand = stand_on(settings, storages.clone());
    let marked = pour(&stand, 0, 2);
    stand.flight.pin(AROUND).unwrap();
    let session = stand.flight.session().to_owned();
    stand.flight.stop();
    (session, marked)
}

/// Настройки диска поменяли — пишет уже другой писатель. Закреплённое он не видел, но стереть не вправе.
#[test]
fn a_kept_moment_survives_a_change_of_disk_settings() {
    for is_memory_on in [false, true] {
        let mut settings = small();
        settings.memory.enabled = is_memory_on;
        let stand = stand(settings.clone());
        let marked = pour(&stand, 0, 2);
        let id = stand.flight.pin(AROUND).unwrap();
        settings.disk.compression = 1;
        stand.flight.apply(settings.clone());
        let written = pour(&stand, marked, 40);
        settings.disk.keep_for = Some(Duration::from_secs(3600));
        settings.disk.compression = 0;
        stand.flight.apply(settings);
        let written = pour(&stand, written, 60);
        assert!(stand.flight.clear_disk());
        pour(&stand, written, 1);
        let session = stand.flight.session().to_owned();
        let left = left_of(&stand.storages, &session, marked);
        assert_eq!(left, marked, "память {is_memory_on}");
        assert!(stand.flight.status().disk.removed_files > 0);
        // Свой момент виден среди происшествий, а не среди прежних.
        assert_eq!(stand.flight.status().disk.kept_before, []);

        assert!(stand.flight.release(id));
        pour(&stand, written, 60);
        assert_eq!(left_of(&stand.storages, &session, marked), 0);
        assert_eq!(pins(&stand.storages), 0, "забыли и на диске");
    }
}

/// Программу закрыли и открыли. Сбережённое цело при квоте, сроке и уборке, о нём сказано, а «забыть» его отпускает.
#[test]
fn a_kept_moment_survives_a_restart_until_it_is_forgotten() {
    let storages = FakeStorages::default();
    let (session, marked) = a_launch_that_kept_something(small(), &storages);
    // Прошёл год: срок хранения давно вышел.
    let long_ago = SystemTime::now() - Duration::from_secs(365 * 24 * 3600);
    for (name, bytes) in common::files_of(&storages, FOLDER) {
        storages.put(FOLDER, &name, bytes, long_ago);
    }
    let stand = stand_on(small(), storages.clone());
    let written = pour(&stand, 0, 60);
    assert!(stand.flight.clear_disk());
    let written = pour(&stand, written, 1);
    assert_eq!(left_of(&storages, &session, marked), marked);
    assert!(stand.storages.peak(FOLDER) as u64 <= QUOTA);
    let status = stand.flight.status().disk;
    let [kept] = &status.kept_before[..] else {
        panic!("{status:?}");
    };
    assert_eq!(kept.kind, Some(TriggerKind::Manual));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let ago = now.as_millis() as i64 - kept.fired_unix_ms.unwrap();
    assert!((0..600_000).contains(&ago), "{ago}");

    assert!(!stand.flight.forget_kept_before("diary.fckept"));
    assert!(stand.flight.forget_kept_before(&kept.name));
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.kept_before, []);
    pour(&stand, written, 60);
    assert_eq!(left_of(&storages, &session, marked), 0);
    assert_eq!(pins(&storages), 0);
}

/// Сберегли одно мгновение, а не весь запуск: файлы о другом времени уходят и в следующем запуске.
#[test]
fn only_the_files_of_the_kept_time_are_held() {
    let storages = FakeStorages::default();
    let first = stand_on(small(), storages.clone());
    let marked = pour(&first, 0, 12);
    let session = first.flight.session().to_owned();
    std::thread::sleep(Duration::from_millis(20));
    let now = Window {
        before: Duration::from_millis(1),
        after: Duration::ZERO,
    };
    first.flight.pin(now).unwrap();
    first.flight.stop();
    let of_first = |ending: &str| {
        let names = storages.names(FOLDER).into_iter();
        let own = names.filter(|name| name.starts_with(&session) && name.ends_with(ending));
        own.count()
    };
    assert!(of_first(".fcjournal") > 1);
    let second = stand_on(small(), storages.clone());
    pour(&second, 0, 1);
    assert!(second.flight.clear_disk());
    pour(&second, 1000, 1);
    assert_eq!((of_first(".fcjournal"), of_first(".fckept")), (1, 1));
    let left = left_of(&storages, &session, marked);
    assert!(left > 0 && left < marked, "{left} из {marked}");
}

/// Чего человек не сберегал, того следующий запуск не держит: рекордер свои находки уступает. «Не уступать» — держит и он.
#[test]
fn only_what_must_not_yield_is_kept_for_the_next_launch() {
    for (when_full, is_kept) in [
        (WhenFull::ReplaceAutomatic, false),
        (WhenFull::KeepAll, true),
    ] {
        let storages = FakeStorages::default();
        let mut settings = small();
        settings.triggers.when_full = when_full;
        let first = stand_on(settings, storages.clone());
        pour(&first, 0, 1);
        first.writer().event(&FAILED).send();
        first.flight.flush(PATIENCE);
        drop(first);
        assert_eq!(pins(&storages) > 0, is_kept, "{when_full:?}");
        // Оставить рукой найденное рекордером — то же, что сберечь.
        let mut settings = small();
        settings.triggers.when_full = when_full;
        let second = stand_on(settings, FakeStorages::default());
        pour(&second, 0, 1);
        second.writer().event(&FAILED).send();
        second.flight.flush(PATIENCE);
        let id = second.flight.status().fragments[0].id;
        assert!(second.flight.keep(id));
        second.flight.flush(PATIENCE);
        assert_eq!(pins(&second.storages), 1);
    }
}

/// Сберегают и то, чего на диске ещё нет: отметка появляется вместе с записью, а без записи её нет.
#[test]
fn a_moment_is_marked_as_soon_as_there_is_something_to_keep() {
    let mut settings = small();
    settings.disk.enabled = false;
    let stand = stand(settings.clone());
    let id: FragmentId = stand.flight.pin(AROUND).unwrap();
    settings.disk.enabled = true;
    settings.triggers.after = Duration::from_secs(60);
    stand.flight.apply(settings);
    std::thread::sleep(Duration::from_millis(5));
    pour(&stand, 0, 1);
    assert_eq!(
        pins(&stand.storages),
        0,
        "о том времени на диске ничего нет"
    );
    assert!(stand.flight.release(id));
    let lasting = Window {
        before: Duration::ZERO,
        after: Duration::from_secs(60),
    };
    stand.flight.pin(lasting).unwrap();
    pour(&stand, 1000, 1);
    assert_eq!(pins(&stand.storages), 1);
}

/// Отметку испортили или записала её другая версия: держится весь её запуск, и человек видит, что отпустить.
#[test]
fn a_damaged_mark_keeps_its_whole_launch() {
    // Портится и начало первого блока, по которому узнают род файла, и содержимое.
    for spoiled_at in [Some(12), None] {
        let storages = FakeStorages::default();
        let (session, marked) = a_launch_that_kept_something(small(), &storages);
        let names = storages.names(FOLDER);
        let mark = names.iter().find(|name| name.ends_with(".fckept")).unwrap();
        let mut bytes = common::files_of(&storages, FOLDER)[mark].clone();
        let place = spoiled_at.unwrap_or(bytes.len() - 1);
        bytes[place] ^= 0xff;
        storages.put(FOLDER, mark, bytes, SystemTime::now());
        let stand = stand_on(small(), storages.clone());
        pour(&stand, 0, 60);
        assert_eq!(left_of(&storages, &session, marked), marked, "{place}");
        let spoiled = KeptBefore {
            name: mark.clone(),
            kind: None,
            fired_unix_ms: None,
        };
        assert_eq!(stand.flight.status().disk.kept_before, [spoiled]);
        // Отпустить можно и такую.
        assert!(stand.flight.forget_kept_before(mark));
        stand.flight.flush(PATIENCE);
        assert_eq!(pins(&storages), 0, "{place}");
    }
}

/// Файлы запуска убрали руками: держать нечего, и отметка уходит сама.
#[test]
fn a_mark_without_files_is_taken_away() {
    let storages = FakeStorages::default();
    let (session, _) = a_launch_that_kept_something(small(), &storages);
    for name in storages.names(FOLDER) {
        if name.starts_with(&session) && name.ends_with(".fcjournal") {
            storages.delete(FOLDER, &name);
        }
    }
    assert_eq!(pins(&storages), 1);
    let stand = stand_on(small(), storages.clone());
    pour(&stand, 0, 1);
    assert_eq!(pins(&storages), 0);
    assert_eq!(stand.flight.status().disk.kept_before, []);
}

/// Отметка ложится на носитель сразу, а не когда придёт следующая глава: программа может погибнуть в любой миг.
#[test]
fn a_mark_reaches_the_disk_without_waiting_for_a_chapter() {
    let stand = stand(small());
    pour(&stand, 0, 1);
    stand.flight.pin(AROUND).unwrap();
    // Имя файла видно раньше, чем записанное переживёт пропажу питания, поэтому ждут обоих. Новых шагов нет, и следующая глава не придёт.
    wait_until("отметка на диске", || {
        let marks = stand.storages.unsettled(FOLDER);
        pins(&stand.storages) == 1 && marks.iter().all(|name| !name.ends_with(".fckept"))
    });
}

/// Файлы прошлого запуска на время перестали открываться. Чьи они и о чём, не узнать, и ничего из них не стирают: ни записей, ни
/// отметки, даже если её разрешили забыть.
#[test]
fn what_cannot_be_read_now_is_left_for_later() {
    let storages = FakeStorages::default();
    let (session, marked) = a_launch_that_kept_something(small(), &storages);
    let names = storages.names(FOLDER);
    storages.forbid_opening(names.clone());
    let blind = stand_on(small(), storages.clone());
    let written = pour(&blind, 0, 60);
    let kept = blind.flight.status().disk.kept_before;
    assert_eq!(kept.len(), 1, "отметка видна и так");
    assert!(blind.flight.forget_kept_before(&kept[0].name));
    pour(&blind, written, 1);
    assert!(blind.flight.status().disk.stuck_files > 0);
    drop(blind);
    storages.forbid_opening(Vec::new());
    let left = storages.names(FOLDER);
    assert!(names.iter().all(|name| left.contains(name)));
    let seeing = stand_on(small(), storages.clone());
    pour(&seeing, 0, 60);
    assert_eq!(left_of(&storages, &session, marked), marked);
}

/// Квота занята до последнего байта, и всё в ней держит человек. Отметкам место находится и тогда: в квоту они не входят, и после
/// перезапуска сбережённое цело.
#[test]
fn a_mark_finds_its_place_when_the_quota_is_full() {
    const MOMENTS: usize = 40;
    let storages = FakeStorages::default();
    let mut settings = small();
    settings.triggers.most_fragments = MOMENTS as u32;
    settings.memory.enabled = false;
    let first = stand_on(settings, storages.clone());
    let lasting = Window {
        before: Duration::from_secs(60),
        after: Duration::from_secs(60),
    };
    first.flight.pin(lasting).unwrap();
    let mut written = pour(&first, 0, 60);
    // Последний хвостик мог и поместиться, но свободного от этого только меньше.
    wait_until("квота держит", || {
        written = pour(&first, written, 1);
        first.flight.status().disk.state == DiskState::QuotaHeld
    });
    let session = first.flight.session().to_owned();
    let marked = left_of(&storages, &session, u64::MAX);
    for _ in 1..MOMENTS {
        first.flight.pin(AROUND).unwrap();
    }
    first.flight.flush(PATIENCE);
    assert_eq!(pins(&storages), MOMENTS);
    let status = first.flight.status().disk;
    assert_eq!(status.unmarked, []);
    let journal = common::files_of(&storages, FOLDER).into_iter();
    let journal = journal.filter(|(name, _)| name.ends_with(".fcjournal"));
    let journal: usize = journal.map(|(_, bytes)| bytes.len()).sum();
    assert_eq!(status.used_bytes, journal as u64, "отметки не в счёт");
    first.flight.stop();

    let second = stand_on(small(), storages.clone());
    pour(&second, 0, 60);
    assert!(second.flight.clear_disk());
    pour(&second, 60_000, 1);
    assert_eq!(second.flight.status().disk.kept_before.len(), MOMENTS);
    assert_eq!(left_of(&storages, &session, u64::MAX), marked);
}

/// Отметку записать не дали. Журнал от этого не встаёт, а о сбережённом честно сказано, что перезапуска оно не переживёт. Дали — отметка
/// ложится сама; забыли раньше — и говорить не о чем.
#[test]
fn a_mark_that_was_not_written_is_told_about() {
    let stand = stand(small());
    let written = pour(&stand, 0, 1);
    stand.storages.forbid_creating(Some(".fckept"));
    let ids = [0, 1].map(|_| stand.flight.pin(AROUND).unwrap());
    let written = pour(&stand, written, 3);
    let status = stand.flight.status().disk;
    assert_eq!(status.unmarked, ids);
    assert_eq!(status.last_failure.as_deref(), Some("permission denied"));
    assert_eq!(
        (status.state, status.skipped_records),
        (DiskState::Writing, 0)
    );
    assert!(stand.flight.release(ids[0]));
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.unmarked, [ids[1]]);
    stand.storages.forbid_creating(None);
    pour(&stand, written, 1);
    assert_eq!(stand.flight.status().disk.unmarked, []);
    assert_eq!(pins(&stand.storages), 1);
}

/// Квота полна, настройки диска поменяли, и до первой новой главы человек сберёг всё, что в ней лежит. Глава после этого не помещается, но
/// просьба исполнена: перезапуск и уборка сбережённого не стирают.
#[test]
fn a_moment_kept_between_two_disk_settings_survives_a_restart() {
    for is_memory_on in [false, true] {
        let storages = FakeStorages::default();
        let mut settings = small();
        settings.memory.enabled = is_memory_on;
        let first = stand_on(settings.clone(), storages.clone());
        let written = pour(&first, 0, 60);
        let session = first.flight.session().to_owned();
        settings.disk.flush_every = Duration::from_secs(59);
        first.flight.apply(settings);
        // Прежний приёмник прощается последней главой, и под неё ещё вправе стереть самый старый файл: о сбережённом его пока не просили.
        assert_eq!(first.flight.flush(PATIENCE), Settled::Everything);
        let kept = left_of(&storages, &session, written);
        assert!(kept > 0 && kept < written, "квота полна");
        first.flight.pin(AROUND).unwrap();
        // Отметке глава не нужна: программа может погибнуть в любой миг.
        wait_until("отметка на диске", || pins(&storages) == 1);
        // Этого больше, чем вся квота. Хвостик в остаток места влезть может, поэтому смотрят на пропущенное, а не на состояние после него.
        pour(&first, written, 20);
        let status = first.flight.status().disk;
        assert!(status.skipped_records > 0, "сбережённое места не уступило");
        assert_eq!(status.unmarked, []);
        first.flight.stop();

        let second = stand_on(small(), storages.clone());
        let newer = pour(&second, 0, 60);
        assert!(second.flight.clear_disk());
        pour(&second, newer, 1);
        assert_eq!(
            left_of(&storages, &session, written),
            kept,
            "память {is_memory_on}"
        );
        assert_eq!(second.flight.status().disk.kept_before.len(), 1);
    }
}

/// Папку занял сосед или носитель пропал, и отметить сбережённое сейчас нельзя. Об этом сказано, а просьба ждёт: папка освободилась — отметка
/// ложится сама, даже если записывать больше нечего.
#[test]
fn a_request_to_keep_waits_for_the_folder() {
    for is_busy in [true, false] {
        let storages = FakeStorages::default();
        let mut settings = small();
        let stand = stand_on(settings.clone(), storages.clone());
        pour(&stand, 0, 1);
        settings.disk.enabled = false;
        stand.flight.apply(settings.clone());
        stand.flight.flush(PATIENCE);
        let neighbour = is_busy.then(|| {
            let neighbour = stand_on(small(), storages.clone());
            pour(&neighbour, 0, 1);
            neighbour
        });
        storages.set_broken(!is_busy);
        settings.disk.enabled = true;
        stand.flight.apply(settings);
        let id = stand.flight.pin(AROUND).unwrap();
        wait_until("сказано, что не отмечено", || {
            stand.flight.status().disk.unmarked == [id]
        });
        assert_eq!(pins(&storages), 0);
        storages.set_broken(false);
        if let Some(neighbour) = neighbour {
            neighbour.flight.stop();
        }
        wait_until("отметка на диске", || pins(&storages) == 1);
        wait_until("сказано, что отмечено", || {
            stand.flight.status().disk.unmarked.is_empty()
        });
        // Папка снова своя, и следующая глава в неё ложится: отдых после отказа кончился вместе с ним.
        pour(&stand, 1000, 1);
        let status = stand.flight.status().disk;
        assert_eq!(
            (status.state, status.skipped_records),
            (DiskState::Writing, 0)
        );
    }
}

/// Последний миг перед просьбой: в нём нет ничего, что уже легло на диск.
const JUST_NOW: Window = Window {
    before: Duration::from_millis(1),
    after: Duration::ZERO,
};

/// Просит сберечь миг, до которого ни одна отправленная глава не дотянулась.
fn keep_just_now(stand: &Stand) -> FragmentId {
    std::thread::sleep(JUST_NOW.before * 5);
    stand.flight.pin(JUST_NOW).unwrap()
}

/// Сберегли то, что на диск уже не поместилось. Отмечать там нечего, и человек об этом знает: перезапуска этот момент не переживёт. Место
/// нашлось, пишет уже другой приёмник, а потерянного на диске так и нет. Не меняет этого и прежний, если успел вернуться к делу: о потерянном он
/// записал лишь то, что оно потеряно.
#[test]
fn a_moment_that_never_reached_the_disk_is_told_about() {
    for does_the_former_come_back in [false, true] {
        let mut settings = small();
        // Не вернётся он, потому что отдыхает после отказа.
        if !does_the_former_come_back {
            settings.disk.retry_after = Duration::from_secs(3600);
        }
        let stand = stand(settings.clone());
        let mut written = pour(&stand, 0, 2);
        let whole = stand.flight.pin(AROUND).unwrap();
        stand.flight.flush(PATIENCE);
        stand.storages.set_capacity(Some(0));
        let lost = keep_just_now(&stand);
        written = pour(&stand, written, 1);
        let status = stand.flight.status().disk;
        assert_eq!(
            (status.state, status.unmarked),
            (DiskState::StorageFull, vec![lost])
        );
        stand.storages.set_capacity(None);
        if does_the_former_come_back {
            wait_until("прежний пишет снова", || {
                written = pour(&stand, written, 1);
                stand.flight.status().disk.state == DiskState::Writing
            });
            assert_eq!(stand.flight.status().disk.unmarked, [lost]);
        }
        settings.disk.flush_every = Duration::from_secs(59);
        stand.flight.apply(settings);
        pour(&stand, written, 1);
        assert_eq!(stand.flight.status().disk.unmarked, [lost]);
        assert_eq!(pins(&stand.storages), 1, "отмечен только целый: {whole:?}");
    }
}

/// Диск не успевал, и главу о сбережённом миге пропустили, а файл пишется дальше тот же. Главы в нём есть и до этого мига, и после, но о самом
/// миге — ничего: человеку сказано и это, а смена настроек, при которой файл читают заново, ответа не меняет.
#[test]
fn a_moment_lost_in_the_middle_of_a_file_is_told_about() {
    let mut settings = small();
    settings.disk.queue_bytes = 32 << 10;
    settings.disk.quota_bytes = 64 << 20;
    settings.disk.segment_bytes = 16 << 20;
    let stand = stand(settings.clone());
    let mut written = pour(&stand, 0, 1);
    let writer = stand.writer();
    let mut write_more = || {
        write_steps(&writer, written..written + 1000);
        written += 1000;
        stand.flight.collect_now();
    };
    stand.storages.set_stuck(true);
    wait_until("очередь полна", || {
        write_more();
        stand.flight.status().disk.state == DiskState::Behind
    });
    // Остаток очереди мал, но глава покороче в него ещё влезла бы: пусть таких не останется.
    (0..3).for_each(|_| write_more());
    let lost = keep_just_now(&stand);
    (0..3).for_each(|_| write_more());
    stand.storages.set_stuck(false);
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    write_more();
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    let journals = stand.storages.names(FOLDER).len() - pins(&stand.storages);
    assert_eq!(journals, 1, "файл один и тот же");
    let status = stand.flight.status().disk;
    assert!(status.skipped_records > 0);
    assert_eq!(
        (status.state, status.unmarked),
        (DiskState::Writing, vec![lost])
    );
    settings.disk.flush_every = Duration::from_secs(59);
    stand.flight.apply(settings);
    assert_eq!(stand.flight.flush(PATIENCE), Settled::Everything);
    assert_eq!(stand.flight.status().disk.unmarked, [lost]);
    assert_eq!(pins(&stand.storages), 0);
}

/// Диск отказал ещё до просьбы, и пробовать его снова будут нескоро: кончилось место или папку с самого начала занял сосед. О том, что миг
/// перезапуска не переживёт, говорят сразу, а не после отдыха.
#[test]
fn a_moment_kept_while_the_disk_rests_is_told_about_at_once() {
    for (is_busy, trouble) in [
        (true, DiskState::FolderBusy),
        (false, DiskState::StorageFull),
    ] {
        let storages = FakeStorages::default();
        let _neighbour = is_busy.then(|| {
            let neighbour = stand_on(small(), storages.clone());
            pour(&neighbour, 0, 1);
            neighbour
        });
        let mut settings = small();
        settings.disk.retry_after = Duration::from_secs(3600);
        let stand = stand_on(settings, storages.clone());
        let mut written = pour(&stand, 0, 1);
        if !is_busy {
            storages.set_capacity(Some(0));
            written = pour(&stand, written, 1);
        }
        assert_eq!(stand.flight.status().disk.state, trouble);
        let lost = keep_just_now(&stand);
        pour(&stand, written, 1);
        assert_eq!(stand.flight.status().disk.unmarked, [lost], "{trouble}");
        assert!(stand.flight.release(lost));
        stand.flight.flush(PATIENCE);
        assert_eq!(stand.flight.status().disk.unmarked, []);
    }
}

/// Запись на диск выключили, кончилось её время или выбрали другую папку, а человек сберегает то, что уже лежит в прежней. Отметка нужна там
/// же, где файлы: иначе следующий запуск их сотрёт. Отпустили — уходит и она.
#[test]
fn a_moment_is_marked_where_its_files_are_after_the_recording_has_left() {
    let changes: [fn(&mut Settings); 3] = [
        |settings| settings.disk.enabled = false,
        |settings| settings.disk.stop_after = Some(Duration::from_secs(1)),
        |settings| settings.disk.folder = Some("another".into()),
    ];
    for change in changes {
        let storages = FakeStorages::default();
        let mut settings = small();
        let first = stand_on(settings.clone(), storages.clone());
        let marked = pour(&first, 0, 2);
        change(&mut settings);
        first.flight.apply(settings.clone());
        if settings.disk.stop_after.is_some() {
            wait_until("время записи вышло", || {
                first.flight.collect_now();
                first.flight.status().disk.state == DiskState::Finished
            });
        }
        let forgotten = first.flight.pin(AROUND).unwrap();
        first.flight.pin(AROUND).unwrap();
        first.flight.flush(PATIENCE);
        assert_eq!(pins(&storages), 2);
        assert!(first.flight.release(forgotten));
        first.flight.flush(PATIENCE);
        assert_eq!(pins(&storages), 1);
        let session = first.flight.session().to_owned();
        first.flight.stop();

        let second = stand_on(small(), storages.clone());
        pour(&second, 0, 60);
        assert_eq!(left_of(&storages, &session, marked), marked);
    }
}

/// Отметку не дали поставить, и тут сменили настройки диска: прежний приёмник закончил, так её и не поставив. Просьба переходит к новому, даже
/// если записывать ему нечего.
#[test]
fn a_request_to_keep_is_taken_over_by_the_next_writer() {
    let mut settings = small();
    // Прежний к этой просьбе вернуться не успеет.
    settings.disk.retry_after = Duration::from_secs(60);
    let stand = stand(settings.clone());
    pour(&stand, 0, 1);
    stand.storages.forbid_creating(Some(".fckept"));
    let id = stand.flight.pin(AROUND).unwrap();
    stand.flight.flush(PATIENCE);
    assert_eq!(stand.flight.status().disk.unmarked, [id]);
    settings.disk.enabled = false;
    stand.flight.apply(settings.clone());
    stand.flight.flush(PATIENCE);
    assert_eq!(
        stand.flight.status().disk.unmarked,
        [id],
        "сказано и теперь"
    );
    stand.storages.forbid_creating(None);
    settings.disk.enabled = true;
    stand.flight.apply(settings);
    wait_until("отметка на диске", || {
        pins(&stand.storages) == 1
    });
    wait_until("сказано, что отмечено", || {
        stand.flight.status().disk.unmarked.is_empty()
    });
}

/// Запись ушла из папки, а отметку в ней поставить не дали. К просьбе возвращаются и там: дали — отметка ложится сама.
#[test]
fn a_mark_in_the_former_folder_is_tried_again() {
    let mut settings = small();
    let stand = stand(settings.clone());
    let written = pour(&stand, 0, 1);
    settings.disk.folder = Some("another".into());
    stand.flight.apply(settings);
    stand.storages.forbid_creating(Some(".fckept"));
    let id = stand.flight.pin(AROUND).unwrap();
    pour(&stand, written, 1);
    assert_eq!(stand.flight.status().disk.unmarked, [id]);
    assert_eq!(pins(&stand.storages), 0);
    stand.storages.forbid_creating(None);
    wait_until("отметка в прежней папке", || {
        stand.flight.collect_now();
        pins(&stand.storages) == 1
    });
    wait_until("сказано, что отмечено", || {
        stand.flight.status().disk.unmarked.is_empty()
    });
}

/// Папка была занята, и к ней собирались вернуться только через минуту, а сосед ушёл сразу. Следующая просьба сберечь открывает её тут же: оба
/// момента отмечены, сказано, что запись идёт, и первая же глава ложится, а не пропускается до конца той минуты.
#[test]
fn a_folder_opened_for_a_mark_is_open_for_the_journal_too() {
    let storages = FakeStorages::default();
    let mut settings = small();
    settings.disk.retry_after = Duration::from_secs(60);
    let stand = stand_on(settings.clone(), storages.clone());
    pour(&stand, 0, 1);
    settings.disk.enabled = false;
    stand.flight.apply(settings.clone());
    stand.flight.flush(PATIENCE);
    let neighbour = stand_on(small(), storages.clone());
    pour(&neighbour, 0, 1);
    settings.disk.enabled = true;
    stand.flight.apply(settings);
    let first = stand.flight.pin(AROUND).unwrap();
    stand.flight.flush(PATIENCE);
    let status = stand.flight.status().disk;
    assert_eq!(
        (status.state, status.unmarked),
        (DiskState::FolderBusy, vec![first])
    );
    let skipped = status.skipped_records;
    neighbour.flight.stop();
    stand.flight.pin(AROUND).unwrap();
    wait_until("обе отметки на диске", || {
        pins(&storages) == 2
    });
    wait_until("папка снова своя", || {
        stand.flight.status().disk.state == DiskState::Writing
    });
    pour(&stand, 1000, 1);
    let status = stand.flight.status().disk;
    assert_eq!(
        (status.state, status.skipped_records),
        (DiskState::Writing, skipped)
    );
}
