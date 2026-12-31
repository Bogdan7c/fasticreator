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
    /// Настройки, ставшие другими: имя и новое значение. Остальное у исполнителей своё — папка канала, например.
    pub(super) changed_settings: Vec<(String, Value)>,
    pub(super) shelves: Shelved,
    pub(super) frames: Vec<Vec<Media>>,
    pub(super) sounds: Vec<Media>,
    /// Показанное в ветке и весь проект после одной отмены. Отказ отменять нечего.
    pub(super) undone: Option<(Value, Value)>,
}

/// Что было до намерения: по этому видно, что рука что-то сделала и что мерили не пустоту.
pub(super) struct Before {
    pub(super) document: Value,
    settings: Value,
    pub(super) frames: Vec<Media>,
    pub(super) sound: Media,
}

pub(super) fn run(way: Way, intent: &Intent, start: &Start, look: Look) -> (Seen, Before) {
    let mut stage = Stage::new(way, start);
    stage.dress(look);
    let shelved_before = stage.shelves();
    let mut before = Before {
        document: stage.document(VariantId::MAIN),
        settings: stage.settings(),
        frames: stage.frames(VariantId::MAIN),
        sound: stage.sound(VariantId::MAIN),
    };
    shelved_before.name_keys(&mut before.document);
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
    forget_who_changed_outside(way, &mut events);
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
    let mut numbers = Numbers::default();
    events.iter_mut().for_each(|event| numbers.translate(event));
    let entries = histories.iter_mut().flatten();
    entries.for_each(|entry| numbers.translate(entry));
    let frames = ids().map(|own| stage.frames(own)).collect();
    let sounds = ids().map(|own| stage.sound(own)).collect();
    let undone = match intent.ends {
        // Отказанное отменять нечего: разницу в отказах назовёт сравнение.
        Ends::Done { undo_in } if refusal.is_none() => {
            stage.undo(undo_in);
            Some((named(stage.document(undo_in)), named(stage.whole())))
        }
        Ends::Done { .. } | Ends::Kept | Ends::Refused(_) => None,
    };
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
    };
    (seen, before)
}

/// Объявленное различие: настройки и полки окно пишет само, не действием ядра, и об их перемене рука рассказывает без
/// клиента и операции. У программы они обязаны быть названы — это проверяют, и только потом убирают у всех.
pub(super) fn forget_who_changed_outside(way: Way, events: &mut [Value]) {
    const OUTSIDE: [&str; 2] = ["settings_changed", "shelf_changed"];
    let outside = events
        .iter_mut()
        .filter(|event| OUTSIDE.iter().any(|name| event["event"] == *name));
    for event in outside {
        let fields = event.as_object_mut().expect("событие");
        for name in ["client", "operation"] {
            let named = fields.remove(name);
            assert!(
                way == Way::Hand || named.is_some(),
                "{way:?}: в событии не назван {name}: {fields:?}"
            );
        }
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
        for (at, (one, other)) in hand.frames[index]
            .iter()
            .zip(&seen.frames[index])
            .enumerate()
        {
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
    if seen.undone != hand.undone {
        let (one, other) = (json!(hand.undone), json!(seen.undone));
        differ(format!("после отмены: {:?}", apart(&one, &other, "")));
    }
    found
}

/// Места, в которых два документа говорят разное: по ним и ищут, кто из двоих прав.
fn apart(one: &Value, other: &Value, path: &str) -> Vec<String> {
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

/// Имена берут из обоих чтений: пропавшая настройка — тоже перемена, и станет она `null`.
pub(super) fn changed(before: &Value, now: &Value) -> Vec<(String, Value)> {
    let by_name = |values: &Value| values.as_object().expect("настройки по именам").clone();
    let (before, now) = (by_name(before), by_name(now));
    let names: std::collections::BTreeSet<&String> = before.keys().chain(now.keys()).collect();
    let moved = names
        .into_iter()
        .filter(|name| before.get(name.as_str()) != now.get(name.as_str()));
    moved
        .map(|name| {
            let value = now.get(name).cloned().unwrap_or(Value::Null);
            (name.clone(), value)
        })
        .collect()
}

/// Значение в сообщении о разнице: целая дорожка на тысячи знаков ничего не объясняет.
fn short(value: &Value) -> String {
    const SHOWN: usize = 120;
    value.to_string().chars().take(SHOWN).collect()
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
        Ends::Done { undo_in } => {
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
                let (undone, _) = hand.undone.as_ref().unwrap();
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
