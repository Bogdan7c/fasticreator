//! Справка по словам сценария.
//!
//! Имена, единицы, пределы и заводские значения берутся из описаний самих ручек: второй их список разошёлся бы
//! с редактором после первой же правки.
use super::{motions, shapes, titles};
use crate::model::{
    shape::{ShapeKind, ShapeKnob},
    text::TextParameter,
};
use property::{Knob, KnobKind, KnobValue, Unit};
use std::fmt::Write as _;

/// Общая часть: то, чего в описаниях ручек нет.
const INTRODUCTION: &str = include_str!("handbook.md");

pub(super) fn handbook() -> String {
    let mut text = INTRODUCTION.to_owned();
    text.push_str("\n## Options of shapes\n");
    let mut told: Vec<&str> = Vec::new();
    for kind in ShapeKind::ALL {
        let own = kind
            .knobs()
            .iter()
            .filter(|knob| !is_given_by_points(kind, knob));
        let own = own.map(|knob| (shapes::name_of(knob), knob));
        let (known, fresh): (Vec<_>, Vec<_>) = own.partition(|(name, _)| told.contains(name));
        let name = match kind {
            ShapeKind::Rectangle => "rect",
            ShapeKind::Path => "pen",
            kind => kind.key(),
        };
        heading(&mut text, name);
        for (name, knob) in &fresh {
            line(&mut text, name, &described(knob));
        }
        if !known.is_empty() {
            let known: Vec<_> = known.iter().map(|(name, _)| *name).collect();
            line(&mut text, "also as above", &known.join(", "));
        }
        told.extend(fresh.iter().map(|(name, _)| *name));
    }
    text.push_str("\n## Options of text\n");
    text.push_str(&titles::handbook());
    for parameter in TextParameter::ALL {
        line(
            &mut text,
            parameter.key(),
            &described(parameter.described().knob()),
        );
    }
    text.push_str(&motions::handbook());
    text
}

/// Концы линии и путь пера сценарий даёт точками, а не ручками.
fn is_given_by_points(kind: ShapeKind, knob: &Knob) -> bool {
    let ends = [ShapeKnob::From.id(), ShapeKnob::To.id()];
    ends.contains(&knob.id()) || (kind == ShapeKind::Path && knob.id() == ShapeKnob::Form.id())
}

fn heading(text: &mut String, name: &str) {
    text.push_str("\n### ");
    text.push_str(name);
    text.push('\n');
}

pub(super) fn line(text: &mut String, name: &str, about: &str) {
    // Запись в строку не отказывает.
    let _ = writeln!(text, "- `{name}`: {about}");
}

/// Что ручка принимает и что стоит сначала.
fn described(knob: &Knob) -> String {
    let unit = |unit: Unit| match unit.suffix() {
        "" => String::new(),
        suffix => format!(" in {suffix}"),
    };
    let takes = match knob.kind() {
        KnobKind::Number(number) => format!(
            "number{}, {} to {}",
            unit(number.unit()),
            number.limits().least,
            number.limits().most
        ),
        KnobKind::Flag { .. } => "true or false".into(),
        KnobKind::Choice(choice) => {
            let names = choice.options().iter().map(|option| option.id.as_str());
            names.collect::<Vec<_>>().join(" | ")
        }
        KnobKind::Color(_) => "color".into(),
        KnobKind::Vector(vector) => format!("list of numbers{}", unit(vector.unit())),
        KnobKind::Gradient(_) => "list of colors".into(),
        KnobKind::Form(_) => "rectangle | ellipse | polygon | star | callout".into(),
        _ => "not for scripts".into(),
    };
    let usual = usual(&knob.default()).map(|usual| format!("; {usual} by default"));
    let about = Some(knob.about()).filter(|about| !about.is_empty());
    let about = about.map(|about| format!(". {about}"));
    [Some(takes), usual, about].into_iter().flatten().collect()
}

fn usual(value: &KnobValue) -> Option<String> {
    match value {
        KnobValue::Number(number) => Some(number.to_string()),
        KnobValue::Flag(is_on) => Some(is_on.to_string()),
        KnobValue::Choice(id) => Some(id.as_str().to_owned()),
        value => value.vector().map(|parts| format!("{parts:?}")),
    }
}
