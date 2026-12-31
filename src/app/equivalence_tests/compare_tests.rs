//! Проверки самого сравнителя: на каждое, что он обязан замечать, — испорченный результат, и он обязан стать красным.
use super::{
    compare::{Seen, Undone, changed, differences, run},
    eye::Media,
    intents,
    numbers::{Numbers, Requests, Senders},
    shelf::{Shelved, name_keys},
    speaker::Speaker,
    stand::direct,
    stand::{Look, SOUND_FRAMES, Stage, Way, moments},
    start::{Start, id},
    *,
};
use crate::test_support::TempDir;
use serde_json::{Value, json};
use std::time::Duration;
use template_file::{AttachedFile, AttachedFont, Attachment, Folder, Manifest, print_of, write};

/// Увиденное, какое могло бы быть: по одной ветке, записи, событию, кадру и куску звука.
fn seen() -> Seen {
    let sample = |number: f32| number.to_le_bytes();
    let sound = Media {
        shape: json!({ "kind": "sound", "rate": 48_000, "channels": 2 }),
        lacking: Vec::new(),
        bytes: [sample(0.0), sample(0.5)].concat(),
    };
    let frame = Media {
        shape: json!({ "kind": "picture", "color": "srgb" }),
        lacking: Vec::new(),
        bytes: vec![10, 20, 30, 255],
    };
    let document = json!({ "project": { "tracks": [] } });
    let mut shelves = Shelved::default();
    shelves
        .files
        .insert("templates/a".to_owned(), json!({ "edition": "1" }));
    Seen {
        refusal: None,
        variants: vec![(VariantId::MAIN, None, None)],
        documents: vec![document.clone()],
        whole: json!({ "variants": { "list": [{ "base": [] }] } }),
        histories: vec![vec![json!({ "label": "Delete", "touched": ["clip:1"] })]],
        events: vec![json!({ "event": "edited", "operation": "операция 1" })],
        changed_settings: vec![("panel".to_owned(), Some(Value::Null))],
        shelves: shelves.clone(),
        frames: vec![vec![("0.25s".to_owned(), frame)]],
        sounds: vec![sound],
        undone: Some(Undone {
            document: document.clone(),
            whole: document,
            histories: vec![Vec::new()],
            events: vec![json!({ "event": "undone" })],
            shelves,
        }),
        told: json!({ "checked": ["0s"] }),
    }
}

type Spoil = (&'static str, fn(&mut Seen));

const SPOILS: [Spoil; 19] = [
    ("чтение рассказало другое", |seen| {
        seen.told["checked"] = json!(["1s"]);
    }),
    ("полка потеряла содержимое", |seen| {
        seen.shelves.files.clear();
    }),
    ("у ветки другая база", |seen| {
        seen.whole["variants"]["list"][0]["base"] = json!(["другое"]);
    }),
    (
        "отмена испортила другую ветку",
        |seen| {
            seen.undone.as_mut().unwrap().whole = json!({});
        },
    ),
    (
        "после отмены история другая",
        |seen| {
            let undone = seen.undone.as_mut().unwrap();
            undone.histories[0].push(json!({ "label": "Delete" }));
        },
    ),
    (
        "после отмены лишнее событие",
        |seen| {
            let undone = seen.undone.as_mut().unwrap();
            undone.events.push(json!({ "event": "shelf_changed" }));
        },
    ),
    ("после отмены полка другая", |seen| {
        seen.undone.as_mut().unwrap().shelves.files.clear();
    }),
    (
        "настройка пропала, а не стала null",
        |seen| {
            seen.changed_settings[0].1 = None;
        },
    ),
    ("кадр взят в другой момент", |seen| {
        seen.frames[0][0].0 = "0.75s".to_owned();
    }),
    (
        "правка задела другой объект",
        |seen| {
            seen.histories[0][0]["touched"] = json!(["clip:2"]);
        },
    ),
    (
        "у принятой работы другой источник",
        |seen| {
            seen.histories[0][0]["from_variant"] = json!(2);
        },
    ),
    (
        "страница истории потерялась",
        |seen| {
            seen.histories[0].clear();
        },
    ),
    ("событие о другой операции", |seen| {
        seen.events[0]["operation"] = json!("операция 2");
    }),
    ("другая частота звука", |seen| {
        seen.sounds[0].shape["rate"] = json!(44_100);
    }),
    (
        "другое цветовое пространство",
        |seen| {
            seen.frames[0][0].1.shape["color"] = json!("display_p3");
        },
    ),
    ("лишние байты звука", |seen| {
        seen.sounds[0].bytes.extend([0, 0, 0]);
    }),
    ("минус ноль вместо нуля", |seen| {
        seen.sounds[0].bytes[..4].copy_from_slice(&(-0.0_f32).to_le_bytes());
    }),
    ("одна точка кадра другая", |seen| {
        seen.frames[0][0].1.bytes[1] += 1;
    }),
    ("кадр посчитан не целиком", |seen| {
        seen.frames[0][0].1.lacking.push("source".to_owned());
    }),
];

#[test]
fn a_spoiled_result_turns_red() {
    let hand = seen();
    assert_eq!(
        differences(Way::Kernel, &hand, &seen()),
        Vec::<String>::new()
    );
    for (what, spoil) in SPOILS {
        let mut other = seen();
        spoil(&mut other);
        let found = differences(Way::Kernel, &hand, &other);
        assert!(!found.is_empty(), "не замечено: {what}");
    }
}

/// Совпавшее у обоих не-число — тоже беда: допуски сравнили бы его с чем угодно.
#[test]
fn a_sound_that_is_not_numbers_turns_red_even_when_both_agree() {
    let spoiled = || {
        let mut seen = seen();
        seen.sounds[0].bytes[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        seen
    };
    let found = differences(Way::Kernel, &spoiled(), &spoiled());
    assert!(
        found.iter().any(|line| line.contains("не число")),
        "{found:?}"
    );
}

/// Настоящие номера у прогонов разные, а чьи они — одно и то же. Чужой на месте своего виден, даже один.
#[test]
fn numbers_are_bound_to_the_real_senders() {
    let told = |launch: &str, actor: u64, base: u64, event: Value| {
        let mut numbers = Numbers::of(Senders {
            actor: protocol::ClientId(actor),
            watcher: protocol::ClientId(actor + 1),
            requests: Requests {
                prefixes: vec![format!("{launch}-")],
                after: Some(1),
            },
            base: protocol::Revision(base),
        });
        let mut event = event;
        numbers.translate(&mut event);
        event
    };
    let event = |operation: &str, client: u64, revision: u64| json!({ "operation": operation, "client": client, "revision": revision, "made_at": 1 });
    let hand = told("a", 1, 7, event("a-2", 1, 8));
    assert_eq!(hand, told("b", 5, 3, event("b-4", 5, 4)));
    for (what, spoiled) in [
        ("чужая операция", event("c-4", 5, 4)),
        ("прежняя операция", event("b-1", 5, 4)),
        ("чужой клиент", event("b-4", 9, 4)),
        ("наблюдатель вместо исполнителя", event("b-4", 6, 4)),
        ("другая версия", event("b-4", 5, 5)),
    ] {
        assert_ne!(hand, told("b", 5, 3, spoiled), "не замечено: {what}");
    }
}

/// Новость, пришедшая после нужной, не остаётся незамеченной.
#[test]
fn a_late_event_is_still_heard() {
    let start = Start::plain();
    let mut stage = Stage::new(Way::Kernel, &start);
    stage.listen();
    let dim = |opacity: f64| json!({ "clip": id(start.shape), "look": { "opacity": opacity } });
    assert_eq!(stage.ask("clip.set_look", dim(10.0)), None);
    let host = stage.host();
    let late = dim(20.0);
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        let mut driver = direct(&host, "late");
        driver
            .edit(VariantId::MAIN, &[("clip.set_look", late)])
            .unwrap();
    });
    // Тишины ждут долго: занятая машина не должна превратить эту проверку в мигающую.
    let events = stage.events_until_quiet(&["edited"], Duration::from_secs(5));
    late.join().unwrap();
    let edits = events.iter().filter(|event| event["event"] == "edited");
    assert_eq!(edits.count(), 2);
}

/// Первый кадр после разреза и его соседи по обе стороны попадают под взгляд.
#[test]
fn frames_are_taken_around_every_cut() {
    let start = Start::plain();
    let split = json!({ "clips": [id(start.shape)], "at": "1s" });
    let cut = Start::plain().prepared(&[("clip.split", split)]);
    let frame = cut
        .project
        .settings()
        .frame_rate()
        .frame_duration()
        .as_secs_f64();
    let taken = moments(&start.project, &cut.project);
    for offset in [-0.5, 0.5, 1.5] {
        let at = format!("{:.4}s", 1.0 + offset * frame);
        assert!(taken.contains(&at), "нет кадра {at}: {taken:?}");
    }
}

/// Шаблон с вынутым приложением или другим семейством шрифта — другая вещь на полке.
#[test]
fn a_template_is_compared_by_what_is_inside_it() {
    let picture = b"picture".to_vec();
    let file = AttachedFile::new(print_of(&picture[..]).unwrap(), "png");
    let read = |family: &str, is_attached: bool| {
        let mut manifest = Manifest::new("5".to_owned(), "9".to_owned());
        manifest.media.push(file.clone());
        manifest.fonts.push(AttachedFont {
            family: family.to_owned(),
            files: Vec::new(),
        });
        let attached = is_attached.then(|| {
            Ok(Attachment {
                folder: Folder::Media,
                file: file.clone(),
                content: Box::new(&picture[..]),
            })
        });
        let folder = TempDir::new("stand-template");
        let target = std::fs::File::create(folder.file("card.fctemplate")).unwrap();
        write(target, &manifest, b"{}", attached.into_iter()).unwrap();
        Shelved::read(folder.path())
    };
    let whole = read("Inter", true);
    assert_eq!(whole, read("Inter", true));
    assert_ne!(whole, read("Inter", false), "приложение вынуто");
    assert_ne!(whole, read("Lora", true), "другое семейство");
}

#[test]
fn a_setting_that_vanished_is_a_change() {
    let before = json!({ "one": 1, "two": 2 });
    let now = json!({ "one": 1, "three": 3 });
    let moved = changed(&before, &now);
    let expected = [
        ("three".to_owned(), Some(json!(3))),
        ("two".to_owned(), None),
    ];
    assert_eq!(moved, expected);
}

#[test]
fn a_template_mark_is_named_by_the_shelf_entry_it_points_at() {
    let keys = [(
        "5".to_owned(),
        "9".to_owned(),
        "templates/Карточка".to_owned(),
    )];
    let named = |key: &str, edition: &str| {
        let mut document =
            json!({ "compounds": [{ "template": { "key": key, "edition": edition } }] });
        name_keys(&mut document, &keys);
        document["compounds"][0]["template"]["key"].clone()
    };
    assert_eq!(named("5", "9"), "запись templates/Карточка");
    assert_eq!(named("5", "8"), "другое издание записи templates/Карточка");
    assert_eq!(named("6", "9"), "ключ без записи на полке");
}

/// История длиннее одной страницы читается целиком.
#[test]
fn a_long_history_is_read_to_its_end() {
    let start = Start::plain();
    let mut stage = Stage::new(Way::Kernel, &start);
    for opacity in [10.0, 20.0, 30.0, 40.0, 50.0] {
        let look = json!({ "clip": id(start.shape), "look": { "opacity": opacity } });
        let refusal = stage.ask("clip.set_look", look);
        assert_eq!(refusal, None);
    }
    assert_eq!(stage.history(VariantId::MAIN).len(), 5);
}

/// Звук меряют там, где его меняют: вырезанное на второй секунде слово в измеренном видно.
#[test]
fn the_measured_sound_reaches_the_place_of_a_cut() {
    let intent = intents::CUT_WORD;
    let start = (intent.start)();
    let (seen, before) = run(Way::Kernel, intent, &start, Look::Usual);
    assert_eq!(seen.refusal, None);
    assert_eq!(before.sound.bytes.len() % SOUND_FRAMES as usize, 0);
    assert_ne!(before.sound.bytes, seen.sounds[0].bytes);
}
