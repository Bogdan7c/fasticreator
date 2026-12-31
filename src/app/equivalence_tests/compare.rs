//! Что сравнивают. Допуски названы здесь, до всякого сравнения.
use super::stand::Look;
use super::{
    stand::{Stage, WAYS, Way},
    start::Start,
    *,
};
use serde_json::Value;

/// Кадр все четверо считают одним кодом на одной видеокарте и без кодека, поэтому точки обязаны совпасть до одной.
const FRAME_TOLERANCE: u8 = 0;
/// Звук идёт одним графом из одного файла без кодека на выходе: отсчёты совпадают побитно.
const SOUND_TOLERANCE: f32 = 0.0;

/// Всё, что наблюдатель увидел после намерения.
pub(super) struct Seen {
    refusal: Option<String>,
    variants: Vec<(VariantId, Option<String>, Option<VariantId>)>,
    documents: Vec<Value>,
    histories: Vec<Vec<(Option<String>, bool)>>,
    events: Vec<Value>,
    /// Настройки, ставшие другими: имя и новое значение. Остальное у исполнителей своё — папка канала, например.
    changed_settings: Vec<(String, Value)>,
    frames: Vec<Vec<u8>>,
    sounds: Vec<Vec<u8>>,
    /// Документ показанной ветки после одной отмены. Отказ отменять нечего.
    undone: Option<Value>,
    /// Ответ чтения, если в документе сделанного не видно.
    told: Value,
}

/// Что было до намерения: по этому видно, что рука что-то сделала и что мерили не пустоту.
pub(super) struct Before {
    document: Value,
    settings: Value,
    told: Value,
    frame: Vec<u8>,
    sound: Vec<u8>,
}

pub(super) fn run(way: Way, intent: &Intent, start: &Start, look: Look) -> (Seen, Before) {
    let mut stage = Stage::new(way, start);
    stage.dress(look);
    let before = Before {
        document: stage.document(VariantId::MAIN),
        settings: stage.settings(),
        told: told(&mut stage, intent, start),
        frame: stage.frame(VariantId::MAIN),
        sound: stage.sound(VariantId::MAIN),
    };
    // Подписываются после чтений: ресурсы, которые брал наблюдатель, намерению не принадлежат.
    stage.listen();
    let refusal = stage.perform(intent, start);
    let now = stage.settings();
    let changed_settings = changed(&before.settings, &now);
    // О настройках клиентам рассказывает поток сторожа: новость приходит чуть позже перемены.
    let events = stage.events(!changed_settings.is_empty());
    let known = stage.variants();
    let variants: Vec<_> = known
        .into_iter()
        .map(|own| (own.id, own.name, own.parent))
        .collect();
    let ids = || variants.iter().map(|own| own.0);
    let documents = ids().map(|own| stage.document(own)).collect();
    let histories = ids().map(|own| stage.history(own)).collect();
    let frames = ids().map(|own| stage.frame(own)).collect();
    let sounds = ids().map(|own| stage.sound(own)).collect();
    let undone = match intent.ends {
        // Отказанное отменять нечего: разницу в отказах назовёт сравнение.
        Ends::Done { undo_in } if refusal.is_none() => {
            stage.undo(undo_in);
            Some(stage.document(undo_in))
        }
        Ends::Done { .. } | Ends::Kept | Ends::Told { .. } | Ends::Refused(_) => None,
    };
    let told = told(&mut stage, intent, start);
    let seen = Seen {
        refusal,
        variants,
        documents,
        histories,
        events,
        changed_settings,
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
        Ends::Told { by, about } => stage.reading(by, about(start)),
        Ends::Done { .. } | Ends::Kept | Ends::Refused(_) => Value::Null,
    }
}

fn loudest(one: &[u8], other: &[u8]) -> f32 {
    let samples = |bytes: &[u8]| {
        let (samples, _) = bytes.as_chunks();
        samples
            .iter()
            .map(|own| f32::from_le_bytes(*own))
            .collect::<Vec<_>>()
    };
    let (one, other) = (samples(one), samples(other));
    assert_eq!(one.len(), other.len(), "кусок звука другой длины");
    let apart = one.iter().zip(&other).map(|(a, b)| (a - b).abs());
    apart.fold(0.0, f32::max)
}

fn farthest(one: &[u8], other: &[u8]) -> u8 {
    assert_eq!(one.len(), other.len(), "кадр другого размера");
    let apart = one.iter().zip(other).map(|(a, b)| a.abs_diff(*b));
    apart.max().unwrap_or(0)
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
            differ(format!(
                "история ветки {variant:?}: {:?}, у руки {:?}",
                seen.histories[index], hand.histories[index]
            ));
        }
        let points = farthest(&hand.frames[index], &seen.frames[index]);
        if points > FRAME_TOLERANCE {
            differ(format!("кадр ветки {variant:?} отличается на {points}"));
        }
        let loud = loudest(&hand.sounds[index], &seen.sounds[index]);
        if loud > SOUND_TOLERANCE {
            differ(format!("звук ветки {variant:?} отличается на {loud}"));
        }
    }
    if seen.changed_settings != hand.changed_settings {
        differ(format!(
            "настройки {:?}, у руки {:?}",
            seen.changed_settings, hand.changed_settings
        ));
    }
    if seen.events != hand.events {
        differ(format!(
            "события {:?}, у руки {:?}",
            seen.events, hand.events
        ));
    }
    if seen.undone != hand.undone {
        differ("после отмены документы разные".to_owned());
    }
    if seen.told != hand.told {
        differ(format!("чтение: {}, у руки {}", seen.told, hand.told));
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

fn changed(before: &Value, now: &Value) -> Vec<(String, Value)> {
    let now = now.as_object().expect("настройки по именам");
    let moved = now
        .iter()
        .filter(|(name, value)| before[name.as_str()] != **value);
    moved
        .map(|(name, value)| (name.clone(), value.clone()))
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
    assert!(
        start_of_hand.frame.iter().any(|byte| *byte > 100),
        "{}: кадр пуст",
        intent.name
    );
    assert!(
        start_of_hand.sound.iter().any(|byte| *byte != 0),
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
                let undone = hand.undone.as_ref().unwrap();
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
        Ends::Told { .. } => {
            assert_eq!(hand.refusal, None, "{}: рука получила отказ", intent.name);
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
