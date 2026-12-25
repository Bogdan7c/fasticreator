//! Сколько места у текста и что делать, когда он не влез.
use crate::typeset::{LetterStyle, TextBlock};

/// Сколькими делениями пополам ищут размер. Каждое вдвое точнее: последнее — меньше тысячной кегля.
/// Не настройка: точнее глаз не увидит, а грубее буквы дёргались бы при наборе.
const HALVINGS: usize = 10;

/// Место для строк.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    /// Строка шире переносится.
    Wrap(f32),
    /// Сначала буквы ужимаются, пока каждый абзац не встанет в `lines` строк. Меньше `least` от своего
    /// размера они не станут: дальше строки переносятся.
    Shrink {
        width: f32,
        least: f32,
        lines: usize,
    },
    /// Строку кончает только сам человек.
    Free,
}

/// Во сколько раз ужать буквы. `fits` отвечает, влезает ли текст, ужатый во столько раз.
pub(crate) fn squeeze(least: f32, mut fits: impl FnMut(f32) -> bool) -> f32 {
    let least = least.clamp(0.01, 1.0);
    if fits(1.0) {
        return 1.0;
    }
    if !fits(least) {
        return least;
    }
    // Слева всегда влезает, справа — нет.
    let (mut good, mut bad) = (least, 1.0);
    for _ in 0..HALVINGS {
        let middle = (good + bad) / 2.0;
        if fits(middle) {
            good = middle;
        } else {
            bad = middle;
        }
    }
    good
}

impl TextBlock {
    /// Тот же текст, ужатый целиком: вместе с промежутками и словами своего размера.
    pub(crate) fn squeezed(&self, scale: f32) -> Self {
        let smaller = |style: &LetterStyle| LetterStyle {
            size: style.size * scale,
            spacing: style.spacing * scale,
            ..style.clone()
        };
        let mut block = self.clone();
        block.style = smaller(&self.style);
        for part in &mut block.parts {
            part.style = smaller(&part.style);
        }
        block
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Alignment, DEFAULT_FAMILY, Fonts, StyledRange, Typeset};

    const WIDTH: f32 = 400.0;

    fn typeset(text: &str, room: Room) -> Typeset {
        Fonts::new().typeset(&block(text, room))
    }

    fn block(text: &str, room: Room) -> TextBlock {
        TextBlock {
            text: text.to_owned(),
            style: LetterStyle {
                family: DEFAULT_FAMILY.to_owned(),
                weight: 400,
                italic: false,
                size: 50.0,
                spacing: 2.0,
            },
            parts: Vec::new(),
            alignment: Alignment::Center,
            line_spacing: 1.0,
            room,
            digits: crate::Digits::AsDrawn,
        }
    }

    fn shrink(least: f32, lines: usize) -> Room {
        Room::Shrink {
            width: WIDTH,
            least,
            lines,
        }
    }

    #[test]
    fn a_short_text_keeps_its_size() {
        let set = typeset("Анна", shrink(0.5, 1));
        assert_eq!((set.scale(), set.lines.len()), (1.0, 1));
        assert_eq!(set.glyphs[0].size, 50.0);
    }

    #[test]
    fn a_long_name_becomes_smaller_until_it_fills_the_line() {
        let set = typeset("Александра Петровская", shrink(0.5, 1));
        assert_eq!(set.lines.len(), 1);
        assert!(set.scale() < 1.0 && set.scale() > 0.5, "{}", set.scale());
        let width = set.bounds().unwrap().width();
        assert!((WIDTH * 0.98..=WIDTH + 0.5).contains(&width), "{width}");
        assert_eq!(set.glyphs[0].size, 50.0 * set.scale());
    }

    #[test]
    fn below_the_limit_the_text_wraps_at_the_smallest_size() {
        let long = "Очень длинная должность, которую в одну строку не уместить";
        let set = typeset(long, shrink(0.6, 1));
        assert_eq!(set.scale(), 0.6);
        assert!(set.lines.len() > 1);
        assert!(set.bounds().unwrap().width() <= WIDTH + 0.5);
    }

    /// В две строки текст влезает крупнее, чем в одну, а слова при этом целы.
    #[test]
    fn two_lines_leave_the_letters_larger_and_never_cut_a_word() {
        let text = "Александра Петровская";
        let (one, two) = (typeset(text, shrink(0.2, 1)), typeset(text, shrink(0.2, 2)));
        assert_eq!(two.lines.len(), 2);
        assert!(two.scale() > one.scale());
        assert!(text[two.lines[0].range.clone()].ends_with(' '));
        let word = typeset(&"щ".repeat(12), shrink(0.2, 2));
        assert_eq!(word.lines.len(), 1, "слово не режут, а ужимают");
    }

    /// Абзацы человек расставил сам: их не склеивают, а меряют каждый.
    #[test]
    fn every_paragraph_is_measured_by_itself() {
        let set = typeset("Анна\nгид", shrink(0.5, 1));
        assert_eq!((set.scale(), set.lines.len()), (1.0, 2));
        let set = typeset("Александра Петровская\nгид", shrink(0.5, 1));
        assert_eq!(set.lines.len(), 2);
        assert!(set.scale() < 1.0);
    }

    #[test]
    fn a_large_word_shrinks_together_with_the_rest() {
        let mut block = block("Анна Петровская-Водкина", shrink(0.2, 1));
        let mut large = block.style.clone();
        large.size = 100.0;
        block.parts.push(StyledRange {
            range: 0.."Анна".len(),
            style: large,
        });
        let set = Fonts::new().typeset(&block);
        let (first, last) = (set.glyphs[0], set.glyphs[set.glyphs.len() - 1]);
        assert!((first.size / last.size - 2.0).abs() < 1e-3);
        assert_eq!(set.lines.len(), 1);
    }

    /// Бегущая строка: сколько бы букв ни было, она одна, а выравнивание равняет строки друг по другу.
    #[test]
    fn a_free_text_is_never_wrapped() {
        let long = "Новости ".repeat(40);
        let set = typeset(&long, Room::Free);
        assert_eq!((set.lines.len(), set.scale()), (1, 1.0));
        let set = typeset("Длинная строка\nгид", Room::Free);
        let middles: Vec<f32> = set
            .lines
            .iter()
            .map(|line| (line.bounds.left + line.bounds.right) / 2.0)
            .collect();
        assert!((middles[0] - middles[1]).abs() < 0.1, "{middles:?}");
        assert!((middles[0] - set.column() / 2.0).abs() < 0.1);
    }

    #[test]
    fn an_empty_text_has_no_troubles() {
        for room in [Room::Free, shrink(0.5, 1), Room::Wrap(WIDTH)] {
            let set = typeset("", room);
            assert_eq!((set.scale(), set.bounds()), (1.0, None), "{room:?}");
            assert!(set.column().is_finite());
        }
    }
}
