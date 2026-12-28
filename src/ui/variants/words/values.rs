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

/// Значение и его единица порознь: в паре «было → стало» единицу повторяют не всегда.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Told {
    value: String,
    unit: &'static str,
}

impl Told {
    const fn new(value: String, unit: &'static str) -> Self {
        Self { value, unit }
    }
}

impl std::fmt::Display for Told {
    fn fmt(&self, line: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(line, "{}{}", self.value, self.unit)
    }
}

/// «0° → 15.4°», но «−6.0 → −9.0 dB»: слово через пробел хватает сказать один раз, а знак без своего числа теряется.
pub(super) fn went(was: &Told, now: &Told) -> String {
    if was.unit == now.unit && now.unit.starts_with(' ') {
        format!("{} → {now}", was.value)
    } else {
        format!("{was} → {now}")
    }
}

/// Значение ручки. `None` — в строку такое не уложить.
pub(super) fn shown(knob: &Knob, value: &Value) -> Option<Told> {
    let plain = |value| Told::new(value, "");
    match knob.kind() {
        KnobKind::Number(_) if is_volume(knob) => {
            let percent = value.as_f64()? as f32;
            Some(decibels(Volume::from_percent(percent).db()))
        }
        KnobKind::Number(number) if number.unit() == Unit::Decibels => {
            let text = fixed(value.as_f64()?, DECIBEL_DECIMALS);
            let text = with_plus(number, value.as_f64()?, text);
            Some(Told::new(text, Unit::Decibels.suffix()))
        }
        KnobKind::Number(number) => {
            let value = value.as_f64()?;
            let text = trimmed(&fixed(value, usize::from(number.decimals()))).to_owned();
            let text = with_plus(number, value, text);
            Some(Told::new(text, number.unit().suffix()))
        }
        KnobKind::Flag { .. } => value.as_bool().map(on_or_off).map(plain),
        KnobKind::Choice(choice) => {
            let option = choice.option(Id::new(value.as_str()?)?)?;
            Some(plain(option.name.clone()))
        }
        KnobKind::Vector(vector) => {
            let parts = value.get("vector")?.as_array()?;
            let parts = parts.iter().map(|part| part.as_f64().map(short));
            let parts = parts.collect::<Option<Vec<_>>>()?.join(", ");
            Some(Told::new(parts, vector.unit().suffix()))
        }
        _ => None,
    }
}

/// Плюс стоит у поправки — яркости, усиления: он говорит, прибавили или убавили. Место и угол — не поправки, хотя ноль и у
/// них посередине.
fn with_plus(knob: &NumberKnob, value: f64, text: String) -> String {
    let slider = knob.slider();
    let is_two_sided = slider.least < 0.0 && slider.least == -slider.most;
    let is_correction = is_two_sided && !matches!(knob.unit(), Unit::Degrees | Unit::Pixels);
    if is_correction && value > 0.0 && !is_zero(&text) {
        format!("+{text}")
    } else {
        text
    }
}

fn decibels(value: f64) -> Told {
    if value <= Volume::SILENT.db() {
        return Told::new("silent".to_owned(), "");
    }
    Told::new(fixed(value, DECIBEL_DECIMALS), Unit::Decibels.suffix())
}

/// Округлилось ли число до нуля: ни минуса, ни плюса у него тогда нет.
fn is_zero(text: &str) -> bool {
    text.bytes().all(|byte| !(b'1'..=b'9').contains(&byte))
}

/// Число с настоящим минусом: дефис перед цифрой читается как перенос.
fn fixed(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    let digits = text.trim_start_matches('-');
    if text.starts_with('-') && !is_zero(&text) {
        format!("−{digits}")
    } else {
        digits.to_owned()
    }
}

/// Не больше двух знаков после точки и без нулей в конце.
pub(super) fn short(value: f64) -> String {
    trimmed(&fixed(value, 2)).to_owned()
}

/// «15.0» — это «15», а «15.4» и «100» остаются собой.
fn trimmed(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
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
pub(super) fn short_value(name: &str, value: Option<&Value>) -> Option<Told> {
    let value = value?;
    let plain = |value| Told::new(value, "");
    match name {
        "frame_size" => {
            let side = |name| value.get(name)?.as_u64();
            Some(plain(format!("{}×{}", side("width")?, side("height")?)))
        }
        "frame_rate" => Some(Told::new(short(fraction(value.as_str()?)?), " fps")),
        "tempo" => Some(Told::new(short(value.as_f64()?), " BPM")),
        "meter" => {
            let part = |name| value.get(name)?.as_u64();
            Some(plain(format!("{}/{}", part("beats")?, part("unit")?)))
        }
        "mix.volume" | "master" | "ceiling" => value.as_f64().map(decibels),
        "mix.balance" => value.as_f64().map(side).map(plain),
        "blend" => {
            let mode = BlendMode::from_key(value.as_str()?)?;
            Some(plain(mode.label().to_owned()))
        }
        _ => None,
    }
}

/// Сдвиг звука в сторону, в процентах: минус — это влево.
fn side(balance: f64) -> String {
    let share = fixed(balance.abs(), 0);
    match share.as_str() {
        "0" => "center".to_owned(),
        _ if balance < 0.0 => format!("{share}% left"),
        _ => format!("{share}% right"),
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
