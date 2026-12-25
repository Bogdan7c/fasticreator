//! Слова титра: шрифт, цвет, слои и числовые ручки.
use super::handbook::line;
use super::values::{PLACING, Refusal, Taking, color, unknown};
use crate::model::text::{
    FontChange, Overflow, TextAlignment, TextColor, TextEdit, TextInk, TextLayer, TextParameter,
    ready_templates,
};
use serde_json::Value;

/// Слои, которым хватает цвета: названный цветом слой заодно включается.
const LAYERS: [(&str, TextLayer); 4] = [
    ("outline", TextLayer::Outline),
    ("glow", TextLayer::Glow),
    ("shadow", TextLayer::Shadow),
    ("plate", TextLayer::Plate),
];
const WORDS: [&str; 7] = [
    "style", "font", "weight", "italic", "color", "align", "overflow",
];

/// Слова титра, которых нет среди его числовых ручек.
pub(super) fn handbook() -> String {
    let templates = ready_templates();
    let styles: Vec<_> = templates
        .iter()
        .map(|template| key_of(&template.name))
        .collect();
    let mut text = String::new();
    for (name, about) in [
        ("style", styles.join(" | ")),
        ("font", "name of a font family".into()),
        ("weight", "number, 100 to 900".into()),
        ("italic", "true or false".into()),
        ("color", "color".into()),
        ("align", "left | center | right".into()),
        (
            "overflow",
            "wrap | shrink | free; what a line longer than 'longest' does".into(),
        ),
    ] {
        line(&mut text, name, &about);
    }
    for (name, _) in LAYERS {
        line(&mut text, name, "color; turns this layer on");
    }
    text
}

/// Имя вида в сценарии: `Soft shadow` — это `soft_shadow`.
fn key_of(name: &str) -> String {
    name.to_lowercase().replace(' ', "_")
}

/// Правки титра по ручкам сценария, в том порядке, в котором их применяют.
pub(super) fn edits(mut options: Taking) -> Result<Vec<TextEdit>, Refusal> {
    let mut edits = Vec::new();
    // Готовый вид первым: остальное — правки поверх него.
    if let Some(name) = options.word("style")? {
        let templates = ready_templates();
        let template = templates
            .iter()
            .find(|template| key_of(&template.name) == key_of(&name));
        let template = template.ok_or_else(|| {
            let names: Vec<_> = templates
                .iter()
                .map(|template| key_of(&template.name))
                .collect();
            unknown(&name, names.iter().map(String::as_str))
        })?;
        edits.push(TextEdit::Dress(Box::new(template.clone())));
    }
    if let Some(family) = options.word("font")? {
        edits.push(TextEdit::Font(FontChange::Family(family)));
    }
    if let Some(weight) = options.number("weight")? {
        edits.push(TextEdit::Font(FontChange::Weight(weight as u16)));
    }
    if let Some(italic) = options.read("italic", "true or false", Value::as_bool)? {
        edits.push(TextEdit::Font(FontChange::Italic(italic)));
    }
    if let Some(ink) = ink(&mut options, "color")? {
        let fill = TextInk::Fill;
        edits.push(TextEdit::Ink {
            ink: fill,
            color: ink,
        });
    }
    for (name, layer) in LAYERS {
        if let Some(color) = ink(&mut options, name)? {
            let ink = TextInk::Layer(layer);
            edits.push(TextEdit::Switch { layer, on: true });
            edits.push(TextEdit::Ink { ink, color });
        }
    }
    if let Some(align) = options.word("align")? {
        edits.push(TextEdit::Align(match align.as_str() {
            "left" => TextAlignment::Left,
            "center" => TextAlignment::Center,
            "right" => TextAlignment::Right,
            _ => {
                return Err(format!(
                    "`align` does not take \"{align}\", use left, center or right"
                ));
            }
        }));
    }
    if let Some(overflow) = options.word("overflow")? {
        edits.push(TextEdit::Overflow(match overflow.as_str() {
            "wrap" => Overflow::Wrap,
            "shrink" => Overflow::Shrink,
            "free" => Overflow::Free,
            _ => {
                return Err(format!(
                    "`overflow` does not take \"{overflow}\", use wrap, shrink or free"
                ));
            }
        }));
    }
    let mut numbers = Vec::new();
    for (name, value) in options.rest() {
        let parameter = TextParameter::from_key(&name).ok_or_else(|| {
            let layers = LAYERS.iter().map(|(name, _)| *name);
            let knobs = TextParameter::ALL.into_iter().map(TextParameter::key);
            unknown(
                &name,
                PLACING.into_iter().chain(WORDS).chain(layers).chain(knobs),
            )
        })?;
        let number = super::values::number(&value);
        numbers.push((
            parameter,
            number.ok_or_else(|| format!("`{name}` needs a number"))?,
        ));
    }
    edits.push(TextEdit::Values(numbers));
    Ok(edits)
}

fn ink(options: &mut Taking, name: &str) -> Result<Option<TextColor>, Refusal> {
    let read = options.read(name, "a color like \"#ff7a3d\"", color)?;
    Ok(read.map(|parts| {
        let [red, green, blue, alpha] = parts.map(|part| (part * 255.0).round() as u8);
        TextColor::rgba(red, green, blue, alpha)
    }))
}
