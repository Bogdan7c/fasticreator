//! Проверки самого сравнителя: на каждое, что он обязан замечать, — испорченный результат, и он обязан стать красным.
use super::{
    compare::{Seen, changed, differences, run},
    eye::Media,
    intents,
    numbers::Numbers,
    shelf::{Shelved, name_keys},
    stand::{Look, SOUND_FRAMES, Stage, Way},
    start::{Start, id},
    *,
};
use crate::test_support::TempDir;
use serde_json::{Value, json};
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
        changed_settings: Vec::new(),
        shelves,
        frames: vec![vec![frame]],
        sounds: vec![sound],
        undone: Some((document.clone(), document)),
    }
}

type Spoil = (&'static str, fn(&mut Seen));

const SPOILS: [Spoil; 13] = [
    ("полка потеряла содержимое", |seen| {
        seen.shelves.files.clear();
    }),
    ("у ветки другая база", |seen| {
        seen.whole["variants"]["list"][0]["base"] = json!(["другое"]);
    }),
    (
        "отмена испортила другую ветку",
        |seen| {
            seen.undone.as_mut().unwrap().1 = json!({});
        },
    ),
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
            seen.frames[0][0].shape["color"] = json!("display_p3");
        },
    ),
    ("лишние байты звука", |seen| {
        seen.sounds[0].bytes.extend([0, 0, 0]);
    }),
    ("минус ноль вместо нуля", |seen| {
        seen.sounds[0].bytes[..4].copy_from_slice(&(-0.0_f32).to_le_bytes());
    }),
    ("одна точка кадра другая", |seen| {
        seen.frames[0][0].bytes[1] += 1;
    }),
    ("кадр посчитан не целиком", |seen| {
        seen.frames[0][0].lacking.push("source".to_owned());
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

/// Настоящие номера у прогонов разные, а кто на что ссылается — одно и то же. Сослались на другое — видно.
#[test]
fn numbers_are_translated_and_not_thrown_away() {
    let told = |first: &str, second: &str, undone: &str| {
        let mut numbers = Numbers::default();
        let mut events = [
            json!({ "operation": first, "revision": 7, "made_at": 1 }),
            json!({ "operation": second, "undone": undone, "revision": 9 }),
        ];
        events.iter_mut().for_each(|event| numbers.translate(event));
        events
    };
    assert_eq!(told("a-1", "a-2", "a-1"), told("b-5", "b-8", "b-5"));
    assert_ne!(told("a-1", "a-2", "a-1"), told("b-5", "b-8", "b-8"));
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
        ("three".to_owned(), json!(3)),
        ("two".to_owned(), Value::Null),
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
