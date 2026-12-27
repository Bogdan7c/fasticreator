//! Пакет инцидента: состав и цена до записи, исключение, атомарность, проверка без исходной сессии.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    CARD_LOST, DETAIL, FAILED, FakeStorages, Stand, all_on_one_page, files_of, quiet, stand, steps,
    write_steps,
};
use recorder::{
    Cancel, CaptureRefused, Captured, Choice, Conclusion, Draft, Evidence, ExportError, Fact,
    FlightRecorder, Folders, Hidden, Limit, Missing, Offer, OpenError, Package, Period, PieceKind,
    Ports, Problem, Sensitivity, Settings, Size, TriggerKind, WhyMissing,
};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, Write},
    num::NonZeroUsize,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use trace::{FrameId, Level, Recorder, Subsystem};

const TARGET: &str = "incident";
const SECRET_PATH: &str = "/home/someone/wedding.mp4";
const SECRET_TEXT: &str = "Dear Anna";

/// Свидетельства, какими их принесла бы программа.
#[derive(Default)]
struct Witness {
    /// Какие куски попросили на самом деле.
    asked: Mutex<Vec<String>>,
    /// Кусок, который не получится.
    failing: Option<&'static str>,
    /// Кусок, посреди которого человек передумал.
    cancelled_at: Option<&'static str>,
    /// Во сколько раз больше обещанного окажется документ.
    swollen: usize,
}

fn offer(
    key: &str,
    kind: PieceKind,
    title: &str,
    sensitivity: &[Sensitivity],
    size: Size,
) -> Offer {
    Offer {
        key: key.to_owned(),
        kind,
        title: title.to_owned(),
        format: "JSON".to_owned(),
        extension: "json".to_owned(),
        sensitivity: sensitivity.iter().copied().collect(),
        size,
    }
}

fn document() -> Vec<u8> {
    format!("{{\"title\":\"{SECRET_TEXT}\"}}").into_bytes()
}

impl Evidence for Witness {
    fn facts(&self) -> Vec<Fact> {
        let fact = |kind, name: &str, value: &str| Fact {
            kind,
            name: name.to_owned(),
            value: value.to_owned(),
        };
        vec![
            fact(PieceKind::Build, "commit", "abc123"),
            fact(PieceKind::System, "os", "Linux 7.3"),
            fact(PieceKind::Driver, "driver", "Mesa 25"),
        ]
    }

    fn offers(&self, _period: Period) -> Vec<Offer> {
        vec![
            offer(
                "document",
                PieceKind::Document,
                "wedding, revision 7",
                &[Sensitivity::ProjectText, Sensitivity::FilePaths],
                Size::Exactly(document().len() as u64),
            ),
            offer(
                "settings",
                PieceKind::Settings,
                "settings",
                &[Sensitivity::Settings],
                Size::AtMost(100),
            ),
            offer(
                "inputs",
                PieceKind::Inputs,
                SECRET_PATH,
                &[Sensitivity::FilePaths],
                Size::Unknown,
            ),
        ]
    }

    fn missing(&self) -> Vec<Missing> {
        vec![Missing {
            kind: PieceKind::Seeds,
            why: WhyMissing::NotSupported,
        }]
    }

    fn write(&self, key: &str, to: &mut dyn Write, cancel: &Cancel) -> io::Result<()> {
        self.asked.lock().unwrap().push(key.to_owned());
        if self.failing == Some(key) {
            to.write_all(b"half")?;
            return Err(io::Error::other("не вышло"));
        }
        if self.cancelled_at == Some(key) {
            cancel.cancel();
        }
        match key {
            "document" => {
                for _ in 0..=self.swollen {
                    to.write_all(&document())?;
                }
                Ok(())
            }
            "settings" => to.write_all(b"{}"),
            "inputs" => to.write_all(SECRET_PATH.as_bytes()),
            other => panic!("неизвестный ключ {other}"),
        }
    }
}

/// Закреплённая ошибка с подробностями, захваченный кадр и готовый черновик.
fn incident(settings: Settings, witness: Witness) -> (Stand, Draft, Arc<Witness>) {
    let stand = stand(settings);
    let writer = stand.writer();
    write_steps(&writer, 0..20);
    writer.event(&DETAIL).about(FrameId::new(6)).send();
    let captured = Captured {
        kind: PieceKind::Frame,
        title: "frame 6 before grading".to_owned(),
        format: "rgba8 2x1".to_owned(),
        sensitivity: BTreeSet::from([Sensitivity::Picture]),
        frame: Some(FrameId::new(6)),
        at: stand.journal.now(),
        content: vec![9; 8].into(),
    };
    if stand.flight.wants_capture(FrameId::new(6)) {
        stand.flight.keep_captured(captured).unwrap();
    }
    writer.event(&FAILED).send();
    stand.flight.collect_now();
    std::thread::sleep(Duration::from_millis(2));
    stand.flight.collect_now();
    let id = stand.flight.status().fragments[0].id;
    let witness = Arc::new(witness);
    let draft = stand.flight.draft(id, witness.clone()).unwrap();
    (stand, draft, witness)
}

fn deep() -> Settings {
    let mut settings = quiet();
    settings.memory.levels = common::everything();
    settings.captures.enabled = true;
    settings.captures.every_frame = 3;
    settings
}

fn item(draft: &Draft, kind: PieceKind) -> &recorder::Item {
    draft.items().find(|item| item.kind == kind).unwrap()
}

fn lacking(limits: &[Limit], conclusion: Conclusion) -> Option<&[PieceKind]> {
    let mut limits = limits.iter();
    limits
        .find(|limit| limit.conclusion == conclusion)
        .map(|limit| limit.lacking.as_slice())
}

#[test]
fn contents_and_price_are_known_before_anything_is_written() {
    let (stand, mut draft, witness) = incident(deep(), Witness::default());
    assert!(
        witness.asked.lock().unwrap().is_empty(),
        "содержимого никто не готовил"
    );
    let included = |draft: &Draft| -> Vec<PieceKind> {
        let items = draft.items().filter(|item| item.is_included);
        items.map(|item| item.kind).collect()
    };
    assert_eq!(
        included(&draft),
        [
            PieceKind::Records,
            PieceKind::Causes,
            PieceKind::Build,
            PieceKind::System,
            PieceKind::Driver,
            PieceKind::Settings
        ],
        "личное само не входит"
    );
    let before = draft.total();
    assert!(before.bytes > 0 && before.unmeasured == 0);

    let inputs = item(&draft, PieceKind::Inputs).id;
    let document_id = item(&draft, PieceKind::Document).id;
    let frame = item(&draft, PieceKind::Frame).id;
    for id in [inputs, document_id, frame] {
        assert!(draft.set_included(id, Choice::Include));
    }
    let after = draft.total();
    assert_eq!(after.bytes, before.bytes + document().len() as u64 + 8);
    assert_eq!(after.unmeasured, 1);
    draft.exclude_every(Sensitivity::FilePaths);
    assert!(
        !item(&draft, PieceKind::Document).is_included,
        "в нём тоже пути"
    );
    assert!(item(&draft, PieceKind::Frame).is_included);
    let missing = |kind| Missing {
        kind,
        why: match kind {
            PieceKind::Seeds => WhyMissing::NotSupported,
            PieceKind::Buffer | PieceKind::Sound => WhyMissing::NotCaptured,
            _ => WhyMissing::NotProvided,
        },
    };
    assert_eq!(
        draft.missing(),
        [
            PieceKind::Seeds,
            PieceKind::Tools,
            PieceKind::Buffer,
            PieceKind::Sound,
            PieceKind::Log
        ]
        .map(missing)
    );
    assert_eq!(stand.storages.calls(), 0);
    assert!(stand.storages.folders().is_empty());
}

#[test]
fn a_package_is_read_and_judged_without_the_session() {
    let (stand, mut draft, _) = incident(deep(), Witness::default());
    draft.set_included(item(&draft, PieceKind::Frame).id, Choice::Include);
    let original: Vec<_> = draft.story().entries().to_vec();
    let exported = draft
        .export(Path::new(TARGET), &stand.storages, &Cancel::new())
        .unwrap();
    let storages = stand.storages.clone();
    drop((stand, draft));

    assert_eq!(
        storages.folders(),
        [Path::new(TARGET)],
        "временного не осталось"
    );
    let files = files_of(&storages, TARGET);
    let bytes: usize = files.values().map(Vec::len).sum();
    assert_eq!(bytes as u64, exported.bytes);
    let mut package = Package::open(&storages, Path::new(TARGET)).unwrap();
    let check = package.check().unwrap();
    assert!(check.is_whole(), "{check:?}");
    assert_eq!(package.fired()[0].kind, TriggerKind::Error);
    assert!(package.facts().iter().any(|fact| fact.value == "Mesa 25"));
    assert_eq!(
        storages.unsettled(TARGET),
        Vec::<String>::new(),
        "готовым пакет назван, когда лёг на носитель"
    );
    let (story, _) = package.story(NonZeroUsize::MAX).unwrap().unwrap();
    assert_eq!(story.entries(), original);
    assert!(story.answer(&all_on_one_page()).is_complete);
    assert!(
        story
            .unix_milliseconds(story.entries()[0].written)
            .is_some()
    );
    let frame = package
        .files()
        .iter()
        .find(|file| file.kind == PieceKind::Frame);
    let name = frame.unwrap().name.clone();
    assert_eq!(package.read(&name).unwrap(), [9; 8]);

    // Чего нет, то названо, и вместе с ним — выводы, которых сделать нельзя.
    assert_eq!(check.hidden.len(), 2);
    let limits = &check.limits;
    assert_eq!(
        lacking(limits, Conclusion::TheCause),
        None,
        "причину найти можно"
    );
    assert_eq!(lacking(limits, Conclusion::SomethingDidNotHappen), None);
    assert_eq!(lacking(limits, Conclusion::WhatWasOnScreen), None);
    assert_eq!(
        lacking(limits, Conclusion::SamePicture).unwrap(),
        [PieceKind::Document, PieceKind::Inputs, PieceKind::Seeds]
    );
    assert_eq!(
        lacking(limits, Conclusion::DriverFault).unwrap(),
        [PieceKind::Log]
    );
    assert!(
        lacking(limits, Conclusion::SameRace).is_some(),
        "гонку не обещает никто"
    );
}

#[test]
fn nothing_hidden_leaks_even_by_name() {
    let (stand, draft, witness) = incident(deep(), Witness::default());
    draft
        .export(Path::new(TARGET), &stand.storages, &Cancel::new())
        .unwrap();
    assert_eq!(
        *witness.asked.lock().unwrap(),
        ["settings"],
        "скрытое и не готовили"
    );
    for (name, bytes) in files_of(&stand.storages, TARGET) {
        let text = String::from_utf8_lossy(&bytes);
        for secret in [SECRET_PATH, SECRET_TEXT, "wedding"] {
            assert!(!text.contains(secret), "{secret} в {name}");
        }
    }
    let mut package = Package::open(&stand.storages, Path::new(TARGET)).unwrap();
    let hidden = package.check().unwrap().hidden;
    let document = Hidden {
        kind: PieceKind::Document,
        sensitivity: BTreeSet::from([Sensitivity::ProjectText, Sensitivity::FilePaths]),
    };
    assert!(hidden.contains(&document), "но что оно было, сказано");
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let export = |witness: Witness, prepare: &dyn Fn(&FakeStorages), limit: u64| {
        let mut settings = deep();
        settings.package.share = Sensitivity::ALL.iter().copied().collect();
        settings.package.limit_bytes = limit;
        let (stand, draft, _) = incident(settings, witness);
        prepare(&stand.storages);
        let before = stand.storages.folders();
        let result = draft.export(Path::new(TARGET), &stand.storages, &Cancel::new());
        if result.is_err() {
            assert_eq!(stand.storages.folders(), before, "следов нет");
        }
        result
    };
    const PLENTY: u64 = 1 << 30;
    let cancelled = Witness {
        cancelled_at: Some("document"),
        ..Witness::default()
    };
    let result = export(cancelled, &|_| {}, PLENTY);
    assert!(matches!(result, Err(ExportError::Cancelled)), "{result:?}");

    // Обещал мало, а пишет много: предел действует по ходу дела.
    let swollen = Witness {
        swollen: 100_000,
        ..Witness::default()
    };
    let result = export(swollen, &|_| {}, 1 << 20);
    assert!(
        matches!(result, Err(ExportError::OverLimit { limit_bytes }) if limit_bytes == 1 << 20)
    );

    let result = export(
        Witness::default(),
        &|storages| storages.set_capacity(Some(700)),
        PLENTY,
    );
    let Err(ExportError::Storage(error)) = result else {
        panic!("{result:?}");
    };
    assert_eq!(error.kind(), io::ErrorKind::StorageFull);

    let taken = |storages: &FakeStorages| {
        storages.put(TARGET, "mine.txt", vec![1], SystemTime::now());
    };
    let result = export(Witness::default(), &taken, PLENTY);
    assert!(
        matches!(result, Err(ExportError::TargetIsTaken)),
        "{result:?}"
    );
}

#[test]
fn a_piece_that_could_not_be_prepared_is_missing_and_named() {
    let mut settings = deep();
    settings.package.share = Sensitivity::ALL.iter().copied().collect();
    let witness = Witness {
        failing: Some("document"),
        ..Witness::default()
    };
    let (stand, draft, _) = incident(settings, witness);
    let exported = draft
        .export(Path::new(TARGET), &stand.storages, &Cancel::new())
        .unwrap();
    let failed = Missing {
        kind: PieceKind::Document,
        why: WhyMissing::Failed,
    };
    assert!(exported.missing.contains(&failed));
    let check = Package::open(&stand.storages, Path::new(TARGET))
        .unwrap()
        .check()
        .unwrap();
    assert!(check.is_whole() && check.missing.contains(&failed));
    assert!(
        lacking(&check.limits, Conclusion::SamePicture)
            .unwrap()
            .contains(&PieceKind::Document)
    );
}

#[test]
fn every_damage_is_noticed_and_what_is_whole_is_still_read() {
    let mut settings = deep();
    settings.package.share = Sensitivity::ALL.iter().copied().collect();
    let (stand, draft, _) = incident(settings, Witness::default());
    draft
        .export(Path::new(TARGET), &stand.storages, &Cancel::new())
        .unwrap();
    let whole = files_of(&stand.storages, TARGET);
    let with = |change: &dyn Fn(&str, &mut Vec<u8>)| {
        let storages = FakeStorages::default();
        for (name, bytes) in &whole {
            let mut bytes = bytes.clone();
            change(name, &mut bytes);
            if !bytes.is_empty() {
                storages.put(TARGET, name, bytes, SystemTime::now());
            }
        }
        storages
    };
    for target in whole.keys() {
        for damage in ["порча", "обрыв", "пропажа"] {
            let storages = with(&|name, bytes| {
                if name == target {
                    match damage {
                        "порча" => bytes[0] ^= 0x20,
                        "обрыв" => drop(bytes.pop()),
                        _ => bytes.clear(),
                    }
                }
            });
            let package = Package::open(&storages, Path::new(TARGET));
            if target == "seal.json" || target == "manifest.json" {
                assert!(package.is_err(), "{target}: {damage}");
                continue;
            }
            let check = package.unwrap().check().unwrap();
            assert!(!check.is_whole(), "{target}: {damage}");
            let problem = check.damaged[0].problem;
            assert_eq!(&check.damaged[0].name, target);
            let expected = match damage {
                "порча" => Problem::Damaged,
                "обрыв" => Problem::WrongLength,
                _ => Problem::Absent,
            };
            assert_eq!(problem, expected);
            let is_journal = target.contains("records");
            let cause = lacking(&check.limits, Conclusion::TheCause);
            assert_eq!(cause.is_some(), is_journal, "{target}");
        }
    }

    let unfinished = with(&|name, bytes| {
        if name == "seal.json" {
            bytes.clear();
        }
    });
    let opened = Package::open(&unfinished, Path::new(TARGET)).map(drop);
    assert!(
        matches!(opened, Err(OpenError::NotAPackage)),
        "недописанный пакетом не считается"
    );

    let guest = with(&|_, _| {});
    guest.put(TARGET, "extra.exe", vec![1], SystemTime::now());
    let check = Package::open(&guest, Path::new(TARGET))
        .unwrap()
        .check()
        .unwrap();
    assert_eq!(check.damaged[0].problem, Problem::Unlisted);
}

#[test]
fn a_package_from_afar_cannot_reach_outside_its_folder() {
    let manifest = format!(
        r#"{{"format":1,"created_unix_ms":0,"incident":{{"fired":[],"period":null,
        "started_unix_ms":null,"levels":null}},"facts":[],"files":[{{"name":"../secret",
        "kind":"log","title":"","format":"","sensitivity":[],"bytes":{},"crc32":0}}],
        "hidden":[],"missing":[]}}"#,
        u64::MAX
    );
    let storages = FakeStorages::default();
    let put = |manifest: &str| {
        let sum = crc32(manifest.as_bytes());
        let seal = format!(
            r#"{{"manifest_bytes":{},"manifest_crc32":{sum}}}"#,
            manifest.len()
        );
        storages.put(TARGET, "manifest.json", manifest.into(), SystemTime::now());
        storages.put(TARGET, "seal.json", seal.into(), SystemTime::now());
    };
    put(&manifest);
    let mut package = Package::open(&storages, Path::new(TARGET)).unwrap();
    assert_eq!(
        package.check().unwrap().damaged[0].problem,
        Problem::BadName
    );

    put(r#"{"format":2,"all_is_new":true}"#);
    let opened = Package::open(&storages, Path::new(TARGET)).map(drop);
    assert!(matches!(opened, Err(OpenError::TooNew { format: 2 })));
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(bytes);
    crc.sum()
}

#[test]
fn a_package_remembers_when_details_were_switched_on() {
    let mut settings = quiet();
    let stand = stand(settings.clone());
    write_steps(&stand.writer(), 0..1);
    std::thread::sleep(Duration::from_millis(2));
    let quiet_until = stand.journal.now();
    settings.memory.levels = common::everything();
    stand.flight.apply(settings.clone());
    std::thread::sleep(Duration::from_millis(2));
    let detailed_from = stand.journal.now();
    write_steps(&stand.writer(), 1..2);
    let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
    let to = story.period().unwrap().to;
    let draft = Draft::new(
        story,
        Vec::new(),
        Arc::new(Witness::default()),
        &settings.package,
    );
    let draft = draft.unwrap();
    assert!(lacking(&draft.limits(), Conclusion::TheCause).is_some());
    draft
        .export(Path::new(TARGET), &stand.storages, &Cancel::new())
        .unwrap();
    let mut package = Package::open(&stand.storages, Path::new(TARGET)).unwrap();
    let (packed, _) = package.story(NonZeroUsize::MAX).unwrap().unwrap();
    for story in [draft.story(), &packed] {
        assert_eq!(steps(story), [0, 1]);
        let blind = |from, to| story.blind_below(Level::Trace, Period { from, to });
        assert_eq!(blind(detailed_from, to), []);
        assert_eq!(
            blind(story.entries()[0].written, quiet_until).len(),
            Subsystem::ALL.len()
        );
    }
}

#[test]
fn capture_costs_nothing_while_off_and_obeys_its_limits() {
    let stand = stand(quiet());
    let piece = |bytes: usize, sensitivity| Captured {
        kind: PieceKind::Buffer,
        title: String::new(),
        format: String::new(),
        sensitivity: BTreeSet::from([sensitivity]),
        frame: None,
        at: stand.journal.now(),
        content: vec![0; bytes].into(),
    };
    let flight = &stand.flight;
    let keep = |bytes, sensitivity| flight.keep_captured(piece(bytes, sensitivity));
    assert!(!flight.wants_capture(FrameId::new(0)));
    assert_eq!(keep(1, Sensitivity::Picture), Err(CaptureRefused::Off));

    let mut settings = deep();
    settings.captures.memory_bytes = 1 << 20;
    settings.captures.contents.remove(&Sensitivity::Sound);
    flight.apply(settings.clone());
    assert!(flight.wants_capture(FrameId::new(3)) && !flight.wants_capture(FrameId::new(4)));
    assert!(flight.status().is_deep);
    assert_eq!(keep(1, Sensitivity::Sound), Err(CaptureRefused::NotAllowed));
    assert_eq!(
        keep((1 << 20) + 1, Sensitivity::Picture),
        Err(CaptureRefused::NoRoom)
    );
    for _ in 0..5 {
        keep(400 << 10, Sensitivity::Picture).unwrap();
        assert!(
            flight.status().memory.captured_bytes <= 1 << 20,
            "старое уступило место"
        );
    }
    // Захваченное за закреплённое время держится, пока фрагмент не отпустят.
    stand.writer().event(&CARD_LOST).send();
    flight.collect_now();
    let id = flight.status().fragments[0].id;
    let held = flight.status().memory.captured_bytes;
    std::thread::sleep(Duration::from_millis(1));
    assert_eq!(
        keep(800 << 10, Sensitivity::Picture),
        Err(CaptureRefused::NoRoom)
    );
    settings.captures.enabled = false;
    flight.apply(settings.clone());
    assert_eq!(flight.status().memory.captured_bytes, held);
    flight.release(id);
    flight.apply(settings);
    assert_eq!(flight.status().memory.captured_bytes, 0);
}

/// Свидетельства, забывшие сказать, что внутри.
struct Forgetful;

impl Evidence for Forgetful {
    fn facts(&self) -> Vec<Fact> {
        Vec::new()
    }

    fn offers(&self, _period: Period) -> Vec<Offer> {
        let (key, title) = ("document", "wedding");
        vec![offer(key, PieceKind::Document, title, &[], Size::Unknown)]
    }

    fn missing(&self) -> Vec<Missing> {
        Vec::new()
    }

    fn write(&self, _key: &str, to: &mut dyn Write, _cancel: &Cancel) -> io::Result<()> {
        to.write_all(SECRET_TEXT.as_bytes())
    }
}

#[test]
fn a_piece_that_does_not_say_what_is_inside_stays_out() {
    for share in [&[][..], Sensitivity::ALL] {
        let mut settings = deep();
        settings.package.share = share.iter().copied().collect();
        let stand = stand(settings.clone());
        write_steps(&stand.writer(), 0..1);
        let story = stand.flight.remembered(Duration::from_secs(60)).unwrap();
        let draft = Draft::new(story, Vec::new(), Arc::new(Forgetful), &settings.package);
        let mut draft = draft.unwrap();
        assert!(!item(&draft, PieceKind::Document).is_included);
        draft
            .export(Path::new(TARGET), &stand.storages, &Cancel::new())
            .unwrap();
        for bytes in files_of(&stand.storages, TARGET).values() {
            assert!(!String::from_utf8_lossy(bytes).contains(SECRET_TEXT));
        }
        // Человек видит его в списке и может взять, а отказ от любого вида задевает и его.
        let id = item(&draft, PieceKind::Document).id;
        assert!(draft.set_included(id, Choice::Include));
        assert!(item(&draft, PieceKind::Document).is_included);
        draft.exclude_every(Sensitivity::Sound);
        assert!(!item(&draft, PieceKind::Document).is_included);

        let captured = Captured {
            kind: PieceKind::Buffer,
            title: String::new(),
            format: String::new(),
            sensitivity: BTreeSet::new(),
            frame: None,
            at: stand.journal.now(),
            content: vec![0].into(),
        };
        let kept = stand.flight.keep_captured(captured);
        assert_eq!(kept, Err(CaptureRefused::Unlabelled));
    }
}

/// Настоящая папка на настоящем диске: переименование, имена и чтение одинаковы везде.
#[test]
fn a_real_folder_appears_whole() {
    let place = std::env::temp_dir().join(format!("recorder-package-{}", std::process::id()));
    fs::create_dir_all(&place).unwrap();
    let settings = quiet();
    let journal = Recorder::new(settings.rings()).unwrap();
    let ports = Ports {
        storages: Arc::new(Folders),
        signals: common::signals(),
    };
    let (flight, _) = FlightRecorder::start(journal.clone(), settings.clone(), ports).unwrap();
    write_steps(&journal.writer(&common::WORKER).unwrap(), 0..5);
    let story = flight.remembered(Duration::from_secs(60)).unwrap();
    let draft = Draft::new(
        story,
        Vec::new(),
        Arc::new(Witness::default()),
        &settings.package,
    );
    let draft = draft.unwrap();
    let target = place.join("incident");
    draft.export(&target, &Folders, &Cancel::new()).unwrap();
    let again = draft.export(&target, &Folders, &Cancel::new());
    assert!(matches!(again, Err(ExportError::TargetIsTaken)));
    let check = Package::open(&Folders, &target).unwrap().check().unwrap();
    let found = fs::read_dir(&place).unwrap().count();
    fs::remove_dir_all(&place).unwrap();
    assert!(check.is_whole(), "{check:?}");
    assert_eq!(found, 1);
}
