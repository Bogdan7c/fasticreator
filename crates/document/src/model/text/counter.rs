//! Счётчик: число в тексте титра идёт от начального к написанному.
//!
//! Написанное остаётся итогом: по нему меряют плашки и ряды, поэтому, пока числа бегут, вокруг ничего не
//! дрожит. Вид числа — тройки, дробная часть, знаки вокруг — берётся из самого текста.
use super::{parts::TextPart, parts::TextParts, style::TextStyle};
use sheets::find_number;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextCounter {
    pub enabled: bool,
    pub from: f64,
    /// Сколько пути пройдено, проценты. На 100 в титре ровно то, что написано.
    pub done: f32,
}

essence::essence! {
    struct TextCounter { enabled, from, done }
}

impl Default for TextCounter {
    fn default() -> Self {
        Self {
            enabled: false,
            from: 0.0,
            done: 100.0,
        }
    }
}

/// Есть ли в тексте число, которое можно вести.
pub fn can_count(text: &str) -> bool {
    find_number(text).is_some()
}

/// Текст и его части такими, какими их видно сейчас. `None` — в титре то, что написано.
pub fn counted(text: &str, parts: &TextParts, style: &TextStyle) -> Option<(String, TextParts)> {
    let TextCounter {
        enabled,
        from,
        done,
    } = style.counter;
    if !enabled || done == 100.0 {
        return None;
    }
    let found = find_number(text)?;
    let value = from + (found.value - from) * f64::from(done) / 100.0;
    let shown = found.format.show(value);
    let (start, end) = (found.range.start, found.range.end);
    let mut seen = text.to_owned();
    seen.replace_range(found.range, &shown);
    // Что стояло после числа, сдвигается вместе с ним. Часть числа со своим видом занимает его целиком.
    let moved = |place: usize, inside: usize| match place {
        place if place <= start => place,
        place if place >= end => place - end + start + shown.len(),
        _ => inside,
    };
    let parts = parts.as_slice().iter().map(|part| TextPart {
        range: moved(part.range.start, start)..moved(part.range.end, start + shown.len()),
        style: part.style.clone(),
    });
    // Две части внутри одного числа накрыли бы друг друга: остаётся первая.
    let mut kept: Vec<TextPart> = Vec::new();
    for part in parts {
        let is_free = kept
            .last()
            .is_none_or(|last| last.range.end <= part.range.start);
        if is_free && !part.range.is_empty() {
            kept.push(part);
        }
    }
    let parts = TextParts::restore(kept, &seen).unwrap_or_default();
    Some((seen, parts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::text::PartStyle;

    fn style(from: f64, done: f32) -> TextStyle {
        TextStyle {
            counter: TextCounter {
                enabled: true,
                from,
                done,
            },
            ..TextStyle::default()
        }
    }

    fn shown(text: &str, from: f64, done: f32) -> String {
        let seen = counted(text, &TextParts::default(), &style(from, done));
        seen.map_or_else(|| text.to_owned(), |(text, _)| text)
    }

    #[test]
    fn a_number_runs_to_what_is_written() {
        assert_eq!(shown("$12 500 raised", 0.0, 0.0), "$0 raised");
        assert_eq!(shown("$12 500 raised", 0.0, 50.0), "$6 250 raised");
        assert_eq!(shown("$12 500 raised", 0.0, 100.0), "$12 500 raised");
        assert_eq!(shown("98.6%", 90.0, 50.0), "94.3%");
        // Обратный отсчёт и кривая, которая перелетает цель.
        assert_eq!(shown("0", 10.0, 30.0), "7");
        assert_eq!(shown("100", 0.0, 110.0), "110");
        assert_eq!(shown("no number", 0.0, 50.0), "no number");
    }

    /// Большие числа не теряют последних цифр.
    #[test]
    fn a_large_number_ends_exactly() {
        assert_eq!(shown("8,123,456,789", 0.0, 100.0), "8,123,456,789");
    }

    #[test]
    fn a_coloured_part_stays_on_its_words() {
        let red = PartStyle {
            size: Some(150.0),
            ..PartStyle::default()
        };
        let part = |range| TextPart {
            range,
            style: red.clone(),
        };
        let text = "Up 12 500 now";
        let parts = TextParts::restore(vec![part(3..9), part(10..13)], text).unwrap();
        let (seen, parts) = counted(text, &parts, &style(0.0, 1.0)).unwrap();
        assert_eq!(seen, "Up 125 now");
        let words: Vec<_> = parts
            .as_slice()
            .iter()
            .map(|part| &seen[part.range.clone()])
            .collect();
        assert_eq!(words, ["125", "now"]);
    }
}
