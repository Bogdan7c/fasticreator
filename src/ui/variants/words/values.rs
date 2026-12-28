//! Значения словами: числа ручек, время, цвет, режим наложения.
use crate::model::{blend::BlendMode, sound_mix::Volume};
use property::{Id, Knob, KnobKind, NumberKnob, Unit};
use serde_json::Value;

/// Громкость клипа хранят в процентах, а показывают везде в децибелах.
const VOLUME: &str = "volume";
/// Знаков после точки у децибел: столько же в инспекторе и на линии громкости.
const DECIBEL_DECIMALS: usize = 1;

fn is_volume(knob: &Knob) -> bool {
    let is_percent =
        matches!(knob.kind(), KnobKind::Number(number) if number.unit() == Unit::Percent);
    knob.id().as_str() == VOLUME && is_percent
}

pub(super) fn suffix_of_knob(knob: &Knob) -> &'static str {
    match knob.kind() {
        KnobKind::Number(_) if is_volume(knob) => Unit::Decibels.suffix(),
        KnobKind::Number(number) => number.unit().suffix(),
        KnobKind::Vector(vector) => vector.unit().suffix(),
        _ => "",
    }
}

/// Значение ручки, каким его видят в поле. `None` — в строку такое не уложить.
pub(super) fn shown(knob: &Knob, value: &Value) -> Option<String> {
    match knob.kind() {
        KnobKind::Number(_) if is_volume(knob) => {
            let percent = value.as_f64()? as f32;
            Some(decibels(Volume::from_percent(percent).db()))
        }
        KnobKind::Number(number) => value.as_f64().map(|own| numbered(number, own)),
        KnobKind::Flag { .. } => value.as_bool().map(on_or_off),
        KnobKind::Choice(choice) => {
            let option = choice.option(Id::new(value.as_str()?)?)?;
            Some(option.name.clone())
        }
        KnobKind::Vector(_) => {
            let parts = value.get("vector")?.as_array()?;
            let parts = parts.iter().map(|part| part.as_f64().map(short));
            Some(parts.collect::<Option<Vec<_>>>()?.join(", "))
        }
        _ => None,
    }
}

fn numbered(knob: &NumberKnob, value: f64) -> String {
    let slider = knob.slider();
    // У ручки с нулём посередине плюс говорит, в какую сторону её увели.
    let is_two_sided = slider.least < 0.0 && slider.least == -slider.most;
    let text = fixed(value, usize::from(knob.decimals()));
    if is_two_sided && value > 0.0 {
        format!("+{text}")
    } else {
        text
    }
}

fn decibels(value: f64) -> String {
    if value <= Volume::SILENT.db() {
        return "silent".to_owned();
    }
    fixed(value, DECIBEL_DECIMALS)
}

/// Число с настоящим минусом: дефис перед цифрой читается как перенос.
fn fixed(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let is_zero = text.bytes().all(|byte| !(b'1'..=b'9').contains(&byte));
    let digits = text.trim_start_matches('-');
    if text.starts_with('-') && !is_zero {
        format!("−{digits}")
    } else {
        digits.to_owned()
    }
}

/// Не больше двух знаков после точки и без нулей в конце.
pub(super) fn short(value: f64) -> String {
    let text = fixed(value, 2);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    text.to_owned()
}

fn on_or_off(is_on: bool) -> String {
    if is_on { "on" } else { "off" }.to_owned()
}

pub(super) fn shift(seconds_later: f64) -> String {
    let side = if seconds_later < 0.0 {
        "earlier"
    } else {
        "later"
    };
    format!("{} {side}", seconds(seconds_later.abs()))
}

/// Длина: «0.4 s», «1:05».
pub(super) fn seconds(length: f64) -> String {
    if length >= 60.0 {
        return clock(length);
    }
    format!("{} s", short(length))
}

/// Место на линейке: «0:04.5».
pub fn clock(at: f64) -> String {
    let tenths = (at.max(0.0) * 10.0).round() as u64;
    let (minutes, rest) = (tenths / 600, tenths % 600);
    let tail = if rest % 10 == 0 {
        String::new()
    } else {
        format!(".{}", rest % 10)
    };
    format!("{minutes}:{:02}{tail}", rest / 10)
}

/// Начало и конец в секундах.
pub(super) fn span(place: &Value) -> Option<(f64, f64)> {
    let line = place.get("timeline")?;
    let edge = |name| moment(line.get(name)?);
    Some((edge("start")?, edge("end")?))
}

/// Время языка: «1.5s» или «1001/30000s».
pub(super) fn moment(value: &Value) -> Option<f64> {
    fraction(value.as_str()?.strip_suffix('s')?)
}

pub(super) fn fraction(text: &str) -> Option<f64> {
    let (up, down) = text.split_once('/').unwrap_or((text, "1"));
    let (up, down): (f64, f64) = (up.parse().ok()?, down.parse().ok()?);
    (down != 0.0).then(|| up / down)
}

/// Сколько знаков текста показать в строке: дальше его прочтут на кадре.
const QUOTED: usize = 24;

pub fn quote(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= QUOTED {
        return format!("“{line}”");
    }
    let start: String = line.chars().take(QUOTED).collect();
    format!("“{}…”", start.trim_end())
}

/// Настройки, чьё значение само по себе понятно.
pub(super) fn short_value(name: &str, value: Option<&Value>) -> Option<String> {
    let value = value?;
    match name {
        "frame_size" => {
            let side = |name| value.get(name)?.as_u64();
            Some(format!("{}×{}", side("width")?, side("height")?))
        }
        "frame_rate" => fraction(value.as_str()?).map(short),
        "tempo" => value.as_f64().map(short),
        "meter" => {
            let part = |name| value.get(name)?.as_u64();
            Some(format!("{}/{}", part("beats")?, part("unit")?))
        }
        "mix.volume" | "master" | "ceiling" => value.as_f64().map(decibels),
        "mix.balance" => value.as_f64().map(|own| fixed(own, 0)),
        "blend" => {
            let mode = BlendMode::from_key(value.as_str()?)?;
            Some(mode.label().to_owned())
        }
        _ => None,
    }
}

pub(super) fn suffix_of_named(name: &str) -> &'static str {
    match name {
        "mix.volume" | "master" | "ceiling" => " dB",
        "frame_rate" => " fps",
        "tempo" => " BPM",
        _ => "",
    }
}

/// «Opacity» в середине строки — «opacity», а «XY» остаётся собой.
pub fn lowered(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next();
    let is_word = letters
        .clone()
        .next()
        .is_none_or(|next| !next.is_uppercase());
    match first {
        Some(first) if is_word => first.to_lowercase().chain(letters).collect(),
        _ => name.to_owned(),
    }
}

pub fn raised(name: &str) -> String {
    let mut letters = name.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}
