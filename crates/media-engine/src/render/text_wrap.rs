//! Перенос длинных строк титра: `drawtext` сам строки не переносит, а обрезает по краю кадра.

use crate::{
    error::{EngineError, Result},
    ff::graph::{FilterGraph, Node, Pulled},
};

/// Переносит строки. Измеритель остаётся от прошлого раза: шрифт ищется долго, а при наборе
/// титра меняется только текст.
#[derive(Default)]
pub(super) struct LineWrapper {
    ruler: Option<LineRuler>,
}

impl LineWrapper {
    /// Разбивает текст на строки не шире `limit` пикселей при кегле `font_size`.
    /// Переносы, поставленные пользователем, остаются на своих местах.
    pub(super) fn wrap(&mut self, text: &str, font_size: f64, limit: u32) -> Result<String> {
        let mut ruler = match self.ruler.take() {
            Some(ruler) if ruler.font_size == font_size && ruler.limit == limit => ruler,
            _ => LineRuler::new(font_size, limit)?,
        };
        let wrapped = break_lines(text, |line| ruler.fits(line))?;
        // После ошибки измеритель не сохраняем: состояние его графа неизвестно.
        self.ruler = Some(ruler);
        Ok(wrapped)
    }
}

fn break_lines(text: &str, mut fits: impl FnMut(&str) -> Result<bool>) -> Result<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut rest = paragraph;
        while !rest.trim().is_empty() && !fits(rest)? {
            let end = line_end(rest, &mut fits)?;
            lines.push(rest[..end].trim_end());
            rest = rest[end..].trim_start();
        }
        // Пустая строка осталась от переноса, а не поставлена пользователем: она сдвинула бы титр.
        if !rest.is_empty() || paragraph.is_empty() {
            lines.push(rest);
        }
    }
    Ok(lines.join("\n"))
}

/// Где кончается первая строка: после последнего поместившегося слова, а если не влезло
/// даже первое слово — посреди него.
fn line_end(line: &str, fits: &mut impl FnMut(&str) -> Result<bool>) -> Result<usize> {
    let indent = line.len() - line.trim_start().len();
    let word_ends: Vec<usize> = line
        .char_indices()
        .skip_while(|(at, _)| *at < indent)
        .zip(line[indent..].chars().skip(1))
        .filter(|((_, letter), next)| !letter.is_whitespace() && next.is_whitespace())
        .map(|((at, letter), _)| at + letter.len_utf8())
        .collect();
    if let Some(end) = last_fitting(line, &word_ends, fits)? {
        return Ok(end);
    }
    let letter_ends: Vec<usize> = line
        .char_indices()
        .skip_while(|(at, _)| *at < indent)
        .map(|(at, letter)| at + letter.len_utf8())
        .collect();
    // Хотя бы одна буква в строке остаётся всегда, иначе перенос не закончится.
    Ok(last_fitting(line, &letter_ends, fits)?.unwrap_or(letter_ends[0]))
}

/// Самое дальнее из мест, до которого строка помещается. Замер дорогой, поэтому ищем делением
/// пополам: чем длиннее начало строки, тем оно шире.
fn last_fitting(
    line: &str,
    ends: &[usize],
    fits: &mut impl FnMut(&str) -> Result<bool>,
) -> Result<Option<usize>> {
    let (mut fitting, mut too_long) = (0, ends.len());
    while fitting < too_long {
        let middle = (fitting + too_long) / 2;
        if fits(&line[..ends[middle]])? {
            fitting = middle + 1;
        } else {
            too_long = middle;
        }
    }
    Ok(fitting.checked_sub(1).map(|index| ends[index]))
}

/// Меряет строку самим `drawtext`: он рисует под текстом подложку ровно его ширины.
/// Холст на пиксель шире предела, и закрашенный последний пиксель значит «не поместилось».
struct LineRuler {
    graph: FilterGraph,
    letters: Node,
    output: Node,
    font_size: f64,
    limit: u32,
}

impl LineRuler {
    fn new(font_size: f64, limit: u32) -> Result<Self> {
        let mut graph = FilterGraph::new()?;
        let canvas = graph.add(
            "color",
            &[
                ("color", "black@0".into()),
                ("size", format!("{}x2", limit + 1)),
            ],
        )?;
        let rgba = graph.add("format", &[("pix_fmts", "rgba".into())])?;
        let letters = graph.add(
            "drawtext",
            &[
                ("text", String::new()),
                ("expansion", "none".into()),
                ("fontsize", format!("{font_size:.2}")),
                ("box", "1".into()),
                ("boxcolor", "white".into()),
            ],
        )?;
        let output = graph.add("buffersink", &[])?;
        graph.link(canvas, rgba, 0)?;
        graph.link(rgba, letters, 0)?;
        graph.link(letters, output, 0)?;
        graph.configure()?;
        Ok(Self {
            graph,
            letters,
            output,
            font_size,
            limit,
        })
    }

    fn fits(&mut self, line: &str) -> Result<bool> {
        self.graph.change_option(self.letters, "text", line)?;
        let Pulled::Frame(frame) = self.graph.pull_video(self.output)? else {
            return Err(EngineError::filter("drawtext", "ширина титра не измерена"));
        };
        let last_alpha = self.limit as usize * 4 + 3;
        Ok(frame.data(0)[last_alpha] == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все буквы одной ширины: виден сам перенос, без шрифта.
    fn broken(text: &str, limit: usize) -> String {
        break_lines(text, |line| Ok(line.chars().count() <= limit)).unwrap()
    }

    #[test]
    fn lines_break_between_words_and_keep_own_breaks() {
        assert_eq!(broken("one two three", 20), "one two three");
        assert_eq!(broken("one two three", 7), "one two\nthree");
        assert_eq!(
            broken("one  two\n\nthree four", 5),
            "one\ntwo\n\nthree\nfour"
        );
        assert_eq!(broken("", 5), "");
        assert_eq!(broken("         ", 5), "         ");
    }

    #[test]
    fn a_word_wider_than_the_line_breaks_inside() {
        assert_eq!(broken("Привет", 4), "Прив\nет");
        assert_eq!(broken("да Электричество", 6), "да\nЭлектр\nичеств\nо");
        assert_eq!(broken("abc", 0), "a\nb\nc");
        assert_eq!(broken("  abcdef", 4), "  ab\ncdef");
    }

    #[test]
    fn a_real_font_is_measured() {
        let mut wide = LineRuler::new(100.0, 1000).unwrap();
        // Измеритель один на много строк: длинная не должна влиять на следующую короткую.
        assert!(wide.fits("Title").unwrap());
        assert!(!wide.fits("A long title that does not fit").unwrap());
        assert!(wide.fits("Title").unwrap());

        let mut wrapper = LineWrapper::default();
        let text = "A long title that does not fit into one line";
        for limit in [900, 600] {
            let wrapped = wrapper.wrap(text, 100.0, limit).unwrap();
            assert!(wrapped.lines().count() > 1, "{wrapped}");
            let mut ruler = LineRuler::new(100.0, limit).unwrap();
            for line in wrapped.lines() {
                assert!(ruler.fits(line).unwrap(), "{line}");
            }
            assert_eq!(wrapped.replace('\n', " "), text);
        }
    }
}
