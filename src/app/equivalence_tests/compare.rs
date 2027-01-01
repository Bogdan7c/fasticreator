//! Что сравнивают. Допусков нет: кадр и звук все четверо считают одним кодом на одной видеокарте из одного файла без кодека,
//! поэтому байты обязаны совпасть до одного. Числа звука ещё и обязаны быть числами.
use super::stand::Look;
use super::{
    eye::Media,
    numbers::Numbers,
    shelf::Shelved,
    stand::{Stage, WAYS, Way},
    start::Start,
    *,
};
use serde_json::{Value, json};

/// Всё, что наблюдатель увидел после намерения.
#[derive(Clone, Debug)]
pub(super) struct Seen {
    pub(super) refusal: Option<String>,
    pub(super) variants: Vec<(VariantId, Option<String>, Option<VariantId>)>,
    /// Показанное в каждой ветке.
    pub(super) documents: Vec<Value>,
    /// Проект целиком, с тем, от чего выросла каждая ветка.
    pub(super) whole: Value,
    pub(super) histories: Vec<Vec<Value>>,
    pub(super) events: Vec<Value>,
    /// Настройки, ставшие другими: имя и новое значение, `None` — настройки больше нет. Остальное у исполнителей своё — папка
    /// канала, например.
    pub(super) changed_settings: Vec<(String, Option<Value>)>,
    pub(super) shelves: Shelved,
    /// Кадры каждой ветки вместе с моментами, в которые они взяты.
    pub(super) frames: Vec<Vec<(String, Media)>>,
    pub(super) sounds: Vec<Media>,
    /// Увиденное после одной отмены. Отказ отменять нечего.
    pub(super) undone: Option<Undone>,
    /// Ответ чтения, если в документе сделанного не видно.
    pub(super) told: Value,
}

/// После отмены смотрят заново всё, что она могла тронуть.
#[derive(Clone, Debug)]
pub(super) struct Undone {
    /// Показанное в ветке, где отменяли.
    pub(super) document: Value,
    pub(super) whole: Value,
    pub(super) histories: Vec<Vec<Value>>,
    pub(super) events: Vec<Value>,
    pub(super) shelves: Shelved,
}

/// Что было до намерения: по этому видно, что рука что-то сделала и что мерили не пустоту.
pub(super) struct Before {
    pub(super) document: Value,
    settings: Value,
    pub(super) frames: Vec<Media>,
    pub(super) sound: Media,
    told: Value,
}

pub(super) fn run(way: Way, intent: &Intent, start: &Start, look: Look) -> (Seen, Before) {
    let mut stage = Stage::new(way, start);
    if let Ends::Told { lacks, .. } | Ends::Done { lacks, .. } = intent.ends {
        stage.may_lack(lacks);
    }
    stage.dress(look);
    let shelved_before = stage.shelves();
    let mut before = Before {
        document: stage.document(VariantId::MAIN),
        settings: stage.settings(),
        frames: stage
            .frames(VariantId::MAIN)
            .into_iter()
            .map(|(_, frame)| frame)
            .collect(),
        told: told(&mut stage, intent, start),
        sound: stage.sound(VariantId::MAIN),
    };
    shelved_before.name_keys(&mut before.document);
    let senders = stage.senders();
    // Подписываются после чтений: ресурсы, которые брал наблюдатель, намерению не принадлежат.
    stage.listen();
    let refusal = stage.perform(intent, start);
    let now = stage.settings();
    let changed_settings = changed(&before.settings, &now);
    let shelves = stage.shelves();
    // О настройках и полках клиентам рассказывают чужие потоки: новость приходит чуть позже перемены.
    let mut awaited = Vec::new();
    if !changed_settings.is_empty() {
        awaited.push("settings_changed");
    }
    if shelves.files != shelved_before.files {
        awaited.push("shelf_changed");
    }
    let mut events = stage.events(&awaited);
    let known = stage.variants();
    let variants: Vec<_> = known
        .into_iter()
        .map(|own| (own.id, own.name, own.parent))
        .collect();
    let ids = || variants.iter().map(|own| own.0);
    let named = |mut document: Value| {
        shelves.name_keys(&mut document);
        document
    };
    let documents = ids().map(|own| named(stage.document(own))).collect();
    let whole = named(stage.whole());
    let mut histories: Vec<Vec<Value>> = ids().map(|own| stage.history(own)).collect();
    // Один словарь на события и историю: кто на какую версию и операцию ссылается, так и сверяется.
    let mut numbers = Numbers::of(senders);
    events.iter_mut().for_each(|event| numbers.translate(event));
    let entries = histories.iter_mut().flatten();
    entries.for_each(|entry| numbers.translate(entry));
    let frames = ids().map(|own| stage.frames(own)).collect();
    let sounds = ids().map(|own| stage.sound(own)).collect();
    let undone = match intent.ends {
        // Отказанное отменять нечего: разницу в отказах назовёт сравнение.
        Ends::Done { undo_in, .. } if refusal.is_none() => {
            stage.undo(undo_in);
            let mut events = stage.events(&["undone"]);
            let mut histories: Vec<Vec<Value>> = ids().map(|own| stage.history(own)).collect();
            events.iter_mut().for_each(|event| numbers.translate(event));
            let entries = histories.iter_mut().flatten();
            entries.for_each(|entry| numbers.translate(entry));
            let shelves = stage.shelves();
            let named = |mut document: Value| {
                shelves.name_keys(&mut document);
                document
            };
            Some(Undone {
                document: named(stage.document(undo_in)),
                whole: named(stage.whole()),
                histories,
                events,
                shelves,
            })
        }
        Ends::Done { .. } | Ends::Kept | Ends::Outside | Ends::Told { .. } | Ends::Refused(_) => {
            None
        }
    };
    let told = told(&mut stage, intent, start);
    let seen = Seen {
        refusal,
        variants,
        documents,
        whole,
        histories,
        events,
        changed_settings,
        shelves,
        frames,
        sounds,
        undone,
        told,
    };
    (seen, before)
}

/// Что о сделанном говорит чтение, если намерение его назвало.
fn told(stage: &mut Stage, intent: &Intent, start: &Start) -> Value {
    match intent.ends {
        Ends::Told { by, about, .. } => stage.reading(by, about(start)),
        Ends::Done { .. } | Ends::Kept | Ends::Outside | Ends::Refused(_) => Value::Null,
    }
}

/// Что не так с самим звуком, с чем бы его ни сравнивали: хвост меньше отсчёта или не число на его месте.
fn broken_sound(sound: &Media) -> Option<String> {
    let (samples, tail) = sound.bytes.as_chunks();
    if !tail.is_empty() {
        return Some(format!("лишние байты в конце: {}", tail.len()));
    }
    let mut numbers = samples.iter().map(|own| f32::from_le_bytes(*own));
    let at = numbers.position(|sample| !sample.is_finite())?;
    Some(format!("на месте отсчёта {at} не число"))
}

/// Чем два ресурса различны: описанием или первым байтом.
fn unlike(hand: &Media, seen: &Media) -> Option<String> {
    if hand.shape != seen.shape || hand.lacking != seen.lacking {
        return Some(format!(
            "описание {} {:?}, у руки {} {:?}",
            seen.shape, seen.lacking, hand.shape, hand.lacking
        ));
    }
    if hand.bytes.len() != seen.bytes.len() {
        return Some(format!(
            "длина {} байт, у руки {}",
            seen.bytes.len(),
            hand.bytes.len()
        ));
    }
    let mut pairs = hand.bytes.iter().zip(&seen.bytes);
    let at = pairs.position(|(one, other)| one != other)?;
    Some(format!("байты различны начиная с {at}"))
}

/// Чем увиденное у `way` разошлось с увиденным у руки.
pub(super) fn differences(way: Way, hand: &Seen, seen: &Seen) -> Vec<String> {
    let mut found = Vec::new();
    let mut differ = |what: String| found.push(format!("{way:?}: {what}"));
    if seen.refusal != hand.refusal {
        differ(format!(
            "отказ {:?}, у руки {:?}",
            seen.refusal, hand.refusal
        ));
    }
    if seen.variants != hand.variants {
        differ(format!(
            "ветки {:?}, у руки {:?}",
            seen.variants, hand.variants
        ));
        return found;
    }
    for (index, (variant, ..)) in hand.variants.iter().enumerate() {
        if seen.documents[index] != hand.documents[index] {
            let paths = apart(&hand.documents[index], &seen.documents[index], "");
            differ(format!("документ ветки {variant:?}: {paths:?}"));
        }
        if seen.histories[index] != hand.histories[index] {
            let (one, other) = (json!(hand.histories[index]), json!(seen.histories[index]));
            let paths = apart(&one, &other, "");
            differ(format!("история ветки {variant:?}: {paths:?}"));
        }
        let moments = |frames: &[(String, Media)]| -> Vec<String> {
            frames.iter().map(|(at, _)| at.clone()).collect()
        };
        let (own, their) = (&hand.frames[index], &seen.frames[index]);
        if moments(own) != moments(their) {
            differ(format!("кадры ветки {variant:?} взяты в разные моменты"));
        }
        for ((at, one), (_, other)) in own.iter().zip(their) {
            if let Some(how) = unlike(one, other) {
                differ(format!("кадр {at} ветки {variant:?}: {how}"));
            }
        }
        if let Some(how) = unlike(&hand.sounds[index], &seen.sounds[index]) {
            differ(format!("звук ветки {variant:?}: {how}"));
        }
        for (whose, sound) in [
            ("у руки", &hand.sounds[index]),
            ("здесь", &seen.sounds[index]),
        ] {
            if let Some(how) = broken_sound(sound) {
                differ(format!("звук ветки {variant:?} {whose}: {how}"));
            }
        }
    }
    if seen.whole != hand.whole {
        let paths = apart(&hand.whole, &seen.whole, "");
        differ(format!("проект с ветками: {paths:?}"));
    }
    if seen.changed_settings != hand.changed_settings {
        differ(format!(
            "настройки {:?}, у руки {:?}",
            seen.changed_settings, hand.changed_settings
        ));
    }
    if seen.shelves.files != hand.shelves.files {
        let (one, other) = (json!(hand.shelves.files), json!(seen.shelves.files));
        differ(format!("полки: {:?}", apart(&one, &other, "")));
    }
    if seen.events != hand.events {
        let (one, other) = (json!(hand.events), json!(seen.events));
        differ(format!("события: {:?}", apart(&one, &other, "")));
    }
    let undone = |seen: &Seen| {
        seen.undone.as_ref().map_or(Value::Null, |undone| {
            json!({
                "document": undone.document,
                "whole": undone.whole,
                "histories": undone.histories,
                "events": undone.events,
                "shelves": undone.shelves.files,
            })
        })
    };
    let (one, other) = (undone(hand), undone(seen));
    if one != other {
        differ(format!("после отмены: {:?}", apart(&one, &other, "")));
    }
    if seen.told != hand.told {
        differ(format!("чтение: {}, у руки {}", seen.told, hand.told));
    }
    found
}

/// Места, в которых два документа говорят разное: по ним и ищут, кто из двоих прав.
pub(super) fn apart(one: &Value, other: &Value, path: &str) -> Vec<String> {
    match (one, other) {
        _ if one == other => Vec::new(),
        (Value::Object(one), Value::Object(other)) => {
            let names: std::collections::BTreeSet<_> = one.keys().chain(other.keys()).collect();
            let inner = names.into_iter().flat_map(|name| {
                let (a, b) = (one.get(name), other.get(name));
                let path = format!("{path}/{name}");
                apart(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null), &path)
            });
            inner.collect()
        }
        (Value::Array(one), Value::Array(other)) if one.len() == other.len() => {
            let pairs = one.iter().zip(other).enumerate();
            let inner = pairs.flat_map(|(at, (a, b))| apart(a, b, &format!("{path}/{at}")));
            inner.collect()
        }
        (Value::Array(one), Value::Array(other)) => {
            let mut found = vec![format!("{path}: {} | {}", one.len(), other.len())];
            let pairs = one.iter().zip(other).enumerate();
            found.extend(pairs.flat_map(|(at, (a, b))| apart(a, b, &format!("{path}/{at}"))));
            found
        }
        _ => vec![format!("{path}: {} | {}", short(one), short(other))],
    }
}

/// Имена берут из обоих чтений: пропавшая настройка — тоже перемена, и с `null` её не путают.
pub(super) fn changed(before: &Value, now: &Value) -> Vec<(String, Option<Value>)> {
    let by_name = |values: &Value| values.as_object().expect("настройки по именам").clone();
    let (before, now) = (by_name(before), by_name(now));
    let names: std::collections::BTreeSet<&String> = before.keys().chain(now.keys()).collect();
    let moved = names
        .into_iter()
        .filter(|name| before.get(name.as_str()) != now.get(name.as_str()));
    moved
        .map(|name| (name.clone(), now.get(name).cloned()))
        .collect()
}

/// Значение в сообщении о разнице: целая дорожка на тысячи знаков ничего не объясняет.
fn short(value: &Value) -> String {
    const SHOWN: usize = 120;
    value.to_string().chars().take(SHOWN).collect()
}

/// Не хватило ровно того, о чём предупредили: появится исполнитель — слово уберут.
fn lacks_as_told(intent: &Intent, hand: &Seen, lacks: &[&str]) {
    let frames = || hand.frames.iter().flatten();
    for own in lacks {
        let is_so = frames().any(|(_, frame)| frame.lacking.iter().any(|it| it == own));
        assert!(is_so, "{}: {own} есть на всех кадрах", intent.name);
    }
}

/// Исполняет намерение всеми четырьмя путями и сравнивает увиденное с тем, что вышло у руки.
pub(super) fn all_ways_agree(intent: &Intent) {
    let start = (intent.start)();
    let mut runs = WAYS
        .iter()
        .map(|way| (*way, run(*way, intent, &start, Look::Usual)));
    let (_, (hand, start_of_hand)) = runs.next().unwrap();
    let is_lit = |frame: &Media| frame.bytes.iter().any(|byte| *byte > 100);
    assert!(
        start_of_hand.frames.iter().any(is_lit),
        "{}: кадры пусты",
        intent.name
    );
    assert!(
        start_of_hand.sound.bytes.iter().any(|byte| *byte != 0),
        "{}: звука нет",
        intent.name
    );
    let before = start_of_hand.document.clone();
    let mut found = Vec::new();
    for (way, (seen, _)) in runs {
        found.extend(differences(way, &hand, &seen));
    }
    // Четверо могли согласиться и на пустом месте: намерение обязано сделать то, что названо.
    match intent.ends {
        Ends::Done { undo_in, lacks } => {
            lacks_as_told(intent, &hand, lacks);
            assert_eq!(hand.refusal, None, "{}: рука получила отказ", intent.name);
            let at = hand.variants.iter().position(|own| own.0 == undo_in);
            let after = &hand.documents[at.unwrap()];
            assert!(
                hand.variants.len() > 1 || *after != before,
                "{}: рука ничего не сделала",
                intent.name
            );
            if hand.variants.len() == 1 {
                // Выданные номера не выдают заново и после отмены: счётчик назад не идёт. Между путями он обязан совпасть.
                let undone = &hand.undone.as_ref().unwrap().document;
                let (mut before, mut undone) = (before.clone(), undone.clone());
                for document in [&mut before, &mut undone] {
                    document["project"]["next_number"] = Value::Null;
                }
                let left = apart(&before, &undone, "");
                assert!(
                    left.is_empty(),
                    "{}: одна отмена не вернула всё: {left:?}",
                    intent.name
                );
            }
        }
        Ends::Kept => {
            assert_eq!(hand.refusal, None, "{}: рука получила отказ", intent.name);
            assert!(
                !hand.changed_settings.is_empty(),
                "{}: рука ничего не сделала",
                intent.name
            );
        }
        Ends::Outside => {
            assert_eq!(hand.refusal, None, "{}: рука получила отказ", intent.name);
            assert_eq!(hand.documents[0], before, "{}: тронут проект", intent.name);
        }
        Ends::Told { lacks, .. } => {
            assert_eq!(hand.refusal, None, "{}: рука получила отказ", intent.name);
            lacks_as_told(intent, &hand, lacks);
            assert_eq!(
                hand.documents[0], before,
                "{}: документ не трогают",
                intent.name
            );
            assert_ne!(
                hand.told, start_of_hand.told,
                "{}: рука ничего не сделала",
                intent.name
            );
        }
        Ends::Refused(reason) => {
            assert_eq!(hand.refusal.as_deref(), Some(reason), "{}", intent.name);
            assert_eq!(
                hand.documents[0], before,
                "{}: отказ что-то поменял",
                intent.name
            );
        }
    }
    assert!(found.is_empty(), "{}:\n{}", intent.name, found.join("\n"));
}
