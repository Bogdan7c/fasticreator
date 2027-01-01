//! Части титра со своим видом: слово другого цвета или другим шрифтом.
//!
//! Часть помнит только то, чем отличается от остального титра, поэтому общий размер или шрифт
//! по-прежнему меняются одной ручкой.
use super::style::{TextColor, TextFont};
use crate::model::weight::weighs;
use std::ops::Range;

/// Чем часть отличается от титра. `None` — ничем.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PartStyle {
    pub family: Option<String>,
    pub weight: Option<u16>,
    pub italic: Option<bool>,
    /// Размер в процентах общего.
    pub size: Option<f32>,
    pub color: Option<TextColor>,
}

essence::essence! {
    struct PartStyle { family, weight, italic, size, color }
}

impl PartStyle {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    pub fn font(&self, common: &TextFont) -> TextFont {
        TextFont {
            family: self.family.clone().unwrap_or_else(|| common.family.clone()),
            weight: self.weight.unwrap_or(common.weight),
            italic: self.italic.unwrap_or(common.italic),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextPart {
    /// Байты строки.
    pub range: Range<usize>,
    pub style: PartStyle,
}

essence::essence! {
    struct TextPart { range, style }
}

/// Части по порядку, без наложений и пустых мест внутри; соседние одинаковые слиты.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextParts(Vec<TextPart>);

essence::essence! { struct TextParts(own) }

impl TextParts {
    /// Части из файла. `None` — они не подходят к тексту.
    pub fn restore(parts: Vec<TextPart>, text: &str) -> Option<Self> {
        let mut reached = 0;
        for part in &parts {
            let Range { start, end } = part.range;
            let fits = start >= reached
                && start < end
                && text.is_char_boundary(start)
                && text.is_char_boundary(end);
            if !fits {
                return None;
            }
            reached = end;
        }
        let mut parts = Self(parts);
        parts.tidy();
        Some(parts)
    }

    pub fn as_slice(&self) -> &[TextPart] {
        &self.0
    }

    /// Вид текста перед байтом `at` или сразу после него.
    pub fn style_at(&self, at: usize) -> PartStyle {
        self.0
            .iter()
            .find(|part| part.range.contains(&at))
            .map(|part| part.style.clone())
            .unwrap_or_default()
    }

    /// Меняет вид отрезка; остальной текст остаётся прежним.
    pub(crate) fn restyle(&mut self, range: Range<usize>, change: impl Fn(&mut PartStyle)) {
        if range.is_empty() {
            return;
        }
        let mut edges = vec![range.start, range.end];
        edges.extend(
            self.0
                .iter()
                .flat_map(|part| [part.range.start, part.range.end])
                .filter(|edge| range.contains(edge)),
        );
        edges.sort_unstable();
        edges.dedup();
        let inside: Vec<TextPart> = edges
            .windows(2)
            .map(|edge| {
                let mut style = self.style_at(edge[0]);
                change(&mut style);
                TextPart {
                    range: edge[0]..edge[1],
                    style,
                }
            })
            .collect();
        let mut parts = Vec::with_capacity(self.0.len() + inside.len());
        for part in &self.0 {
            let before = part.range.start..part.range.end.min(range.start);
            let after = part.range.start.max(range.end)..part.range.end;
            for left in [before, after] {
                if !left.is_empty() {
                    parts.push(TextPart {
                        range: left,
                        style: part.style.clone(),
                    });
                }
            }
        }
        parts.extend(inside);
        parts.sort_by_key(|part| part.range.start);
        self.0 = parts;
        self.tidy();
    }

    /// Подстраивает части под правку текста: `removed` заменили на `inserted` байт. Набранное
    /// продолжает вид буквы перед ним, а в начале текста — после него.
    pub(crate) fn follow_edit(&mut self, removed: Range<usize>, inserted: usize) {
        let grown = inserted as isize - removed.len() as isize;
        let owner = self.0.iter().position(|part| {
            let Range { start, end } = part.range;
            if removed.is_empty() {
                (start < removed.start && removed.start <= end)
                    || (removed.start == 0 && start == 0)
            } else {
                // Замена выделенного сохраняет вид его начала.
                part.range.contains(&removed.start)
            }
        });
        let shift = |edge: usize| {
            if edge >= removed.end {
                edge.saturating_add_signed(grown)
            } else {
                edge.min(removed.start)
            }
        };
        let filled = removed.start..removed.start + inserted;
        for (index, part) in self.0.iter_mut().enumerate() {
            let Range { start, end } = part.range;
            let (mut from, mut to) = (shift(start), shift(end));
            if Some(index) == owner {
                from = from.min(filled.start);
                to = to.max(filled.end);
            } else if start >= removed.start {
                // Чужая часть начинается не раньше конца набранного.
                from = from.max(filled.end);
                to = to.max(from);
            } else {
                to = to.min(filled.start);
            }
            part.range = from..to;
        }
        self.tidy();
    }

    fn tidy(&mut self) {
        self.0
            .retain(|part| !part.range.is_empty() && !part.style.is_plain());
        self.0.dedup_by(|next, previous| {
            let joined = previous.range.end == next.range.start && previous.style == next.style;
            if joined {
                previous.range.end = next.range.end;
            }
            joined
        });
    }
}

/// Чем новая строка отличается от прежней: какие байты прежней заменены и сколькими.
pub fn text_edit(before: &str, after: &str) -> (Range<usize>, usize) {
    let common = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b)
            .take_while(|(a, b)| a == b)
            .map(|(letter, _)| letter.len_utf8())
            .sum::<usize>()
    };
    let start = common(&mut before.chars(), &mut after.chars());
    let end = common(
        &mut before[start..].chars().rev(),
        &mut after[start..].chars().rev(),
    );
    (start..before.len() - end, after.len() - end - start)
}

impl crate::model::weight::Weight for TextParts {
    fn heap(&self) -> usize {
        self.0.heap()
    }
}

weighs!(TextPart {
    heap: [style],
    lists: [],
    plain: [],
    shared: [range],
});
weighs!(PartStyle {
    heap: [family],
    lists: [],
    plain: [weight, italic, size, color],
    shared: [],
});

#[cfg(test)]
mod tests {
    use super::*;

    const RED: TextColor = TextColor::rgba(255, 0, 0, 255);

    fn red(range: Range<usize>) -> TextParts {
        let mut parts = TextParts::default();
        parts.restyle(range, |style| style.color = Some(RED));
        parts
    }

    fn ranges(parts: &TextParts) -> Vec<(usize, usize)> {
        parts
            .0
            .iter()
            .map(|part| (part.range.start, part.range.end))
            .collect()
    }

    /// Правит текст и отдаёт, где после этого лежит красное.
    fn typed(range: Range<usize>, before: &str, after: &str) -> Vec<(usize, usize)> {
        let mut parts = red(range);
        let (removed, inserted) = text_edit(before, after);
        parts.follow_edit(removed, inserted);
        assert!(TextParts::restore(parts.0.clone(), after).is_some());
        ranges(&parts)
    }

    #[test]
    fn a_part_follows_typing_before_inside_and_after_it() {
        assert_eq!(typed(4..7, "abc def ghi", "Xabc def ghi"), [(5, 8)]);
        assert_eq!(typed(4..7, "abc def ghi", "abc dXef ghi"), [(4, 8)]);
        assert_eq!(typed(4..7, "abc def ghi", "abc def gXhi"), [(4, 7)]);
        // Продолжение слова остаётся красным, а набранное перед ним — нет.
        assert_eq!(typed(4..7, "abc def ghi", "abc defX ghi"), [(4, 8)]);
        assert_eq!(typed(4..7, "abc def ghi", "abc Xdef ghi"), [(5, 8)]);
        assert_eq!(typed(0..3, "abc def", "Xabc def"), [(0, 4)]);
    }

    #[test]
    fn deleting_shrinks_and_removes_parts() {
        assert_eq!(typed(4..7, "abc def ghi", "abc f ghi"), [(4, 5)]);
        assert_eq!(typed(4..7, "abc def ghi", "abc  ghi"), []);
        assert_eq!(typed(4..7, "abc def ghi", "abf ghi"), [(2, 3)]);
        assert_eq!(typed(4..7, "abc def ghi", ""), []);
    }

    #[test]
    fn letters_of_two_bytes_are_never_cut() {
        let (removed, inserted) = text_edit("Привет", "Прювет");
        assert_eq!((removed, inserted), (4..6, 2));
        assert_eq!(typed(4..12, "Привет", "Пр-ивет"), [(5, 13)]);
    }

    #[test]
    fn restyling_splits_and_merges_parts() {
        let mut parts = red(2..8);
        parts.restyle(4..6, |style| style.weight = Some(700));
        assert_eq!(ranges(&parts), [(2, 4), (4, 6), (6, 8)]);
        assert_eq!(parts.style_at(5).color, Some(RED), "цвет сохранился");
        parts.restyle(4..6, |style| style.weight = None);
        assert_eq!(ranges(&parts), [(2, 8)], "одинаковые соседи слились");
        parts.restyle(0..20, |style| style.color = None);
        assert!(parts.as_slice().is_empty());
    }

    #[test]
    fn broken_parts_from_a_file_are_refused() {
        let part = |range| TextPart {
            range,
            style: PartStyle {
                weight: Some(700),
                ..PartStyle::default()
            },
        };
        assert!(TextParts::restore(vec![part(0..2)], "Да").is_some());
        for broken in [
            vec![part(0..1)],
            vec![part(0..40)],
            vec![part(2..2)],
            vec![part(2..4), part(0..2)],
            vec![part(0..4), part(2..4)],
        ] {
            assert!(
                TextParts::restore(broken.clone(), "Да").is_none(),
                "{broken:?}"
            );
        }
    }
}
