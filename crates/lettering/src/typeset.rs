//! Расстановка букв: переносы, выравнивание и место каждого знака.
use crate::fonts::DEFAULT_FAMILY;
use parley::{
    AlignmentOptions, FontContext, FontData, FontFamily, FontFamilyName, FontStyle, FontWeight,
    Layout, LayoutContext, LineHeight, OverflowWrap, StyleProperty,
};
use std::{
    borrow::Cow,
    hash::{Hash, Hasher},
    ops::Range,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    Left,
    Center,
    Right,
}

/// Чем набрана буква.
#[derive(Clone, Debug, PartialEq)]
pub struct LetterStyle {
    pub family: String,
    /// 400 — обычный, 700 — жирный.
    pub weight: u16,
    pub italic: bool,
    pub size: f32,
    /// Добавка к промежутку между буквами.
    pub spacing: f32,
}

/// Стиль части текста.
#[derive(Clone, Debug, PartialEq)]
pub struct StyledRange {
    /// Байты строки.
    pub range: Range<usize>,
    pub style: LetterStyle,
}

/// Что набрать.
#[derive(Clone, Debug, PartialEq)]
pub struct TextBlock {
    pub text: String,
    pub style: LetterStyle,
    /// Части со своим стилем. По порядку и без наложений.
    pub parts: Vec<StyledRange>,
    pub alignment: Alignment,
    /// Множитель к обычной высоте строки шрифта.
    pub line_spacing: f32,
    /// Строка длиннее этой ширины переносится.
    pub width: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Rect {
    pub fn width(&self) -> f32 {
        self.right - self.left
    }

    pub fn height(&self) -> f32 {
        self.bottom - self.top
    }
}

/// Конкретное начертание: файл, положение осей и поправки, которых нет в самом шрифте.
#[derive(Clone, Debug)]
pub struct Face {
    pub(crate) font: FontData,
    pub(crate) coords: Vec<i16>,
    /// Наклон в градусах, если курсива в шрифте нет.
    skew_degrees: i32,
    /// Жирного начертания нет: буквы надо утолстить.
    emboldened: bool,
}

/// Утолщение каждого края в долях кегля. Столько же добавляет FreeType.
const SWELL: f32 = 1.0 / 48.0;

impl Face {
    /// На сколько раздвинуть края буквы, в долях кегля.
    pub fn swell(&self) -> f32 {
        if self.emboldened { SWELL } else { 0.0 }
    }

    pub(crate) fn slant(&self) -> f32 {
        (self.skew_degrees as f32).to_radians().tan()
    }

    fn key(&self) -> (u64, u32, &[i16], i32, bool) {
        (
            self.font.data.id(),
            self.font.index,
            &self.coords,
            self.skew_degrees,
            self.emboldened,
        )
    }
}

impl PartialEq for Face {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Face {}

impl Hash for Face {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

/// Знак на своём месте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Номер начертания в [`Typeset::faces`].
    pub face: usize,
    pub glyph: u32,
    /// Начало знака на опорной линии.
    pub x: f32,
    pub baseline: f32,
    pub size: f32,
    /// Номер части в [`TextBlock::parts`]; `None` — основной стиль.
    pub part: Option<usize>,
    /// Номер буквы, слова и строки по порядку чтения; пробелы не считаются.
    pub letter: usize,
    pub word: usize,
    pub line: usize,
    /// Место буквы по горизонтали: вокруг его середины она вращается.
    pub left: f32,
    pub right: f32,
}

/// Строка после переносов.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// Байты исходного текста.
    pub range: Range<usize>,
    /// Место набранного без пробелов в конце.
    pub bounds: Rect,
    pub baseline: f32,
}

/// Набранный текст. Начало координат — левый верхний угол полосы шириной [`TextBlock::width`].
#[derive(Clone)]
pub struct Typeset {
    pub(crate) layout: Layout<usize>,
    pub faces: Vec<Face>,
    pub glyphs: Vec<PlacedGlyph>,
    pub lines: Vec<Line>,
    pub letter_count: usize,
    pub word_count: usize,
}

/// Кисть parley — номер части плюс один; ноль — основной стиль.
const MAIN_STYLE: usize = 0;

impl Typeset {
    pub(crate) fn new(
        fonts: &mut FontContext,
        scratch: &mut LayoutContext<usize>,
        block: &TextBlock,
    ) -> Self {
        // Соседние пиксели при наборе не важны: титр рисуется в любом масштабе.
        let quantize = false;
        let mut builder = scratch.ranged_builder(fonts, &block.text, 1.0, quantize);
        for property in properties(&block.style, MAIN_STYLE) {
            builder.push_default(property);
        }
        builder.push_default(StyleProperty::LineHeight(LineHeight::MetricsRelative(
            block.line_spacing,
        )));
        // Слово длиннее строки режется, а не уходит за край кадра.
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        for (index, part) in block.parts.iter().enumerate() {
            for property in properties(&part.style, index + 1) {
                builder.push(property, part.range.clone());
            }
        }
        let mut layout = builder.build(&block.text);
        let alignment = match block.alignment {
            Alignment::Left => parley::Alignment::Left,
            Alignment::Center => parley::Alignment::Center,
            Alignment::Right => parley::Alignment::Right,
        };
        // Выравнивание применяется при разбивке на строки, поэтому задаётся до неё.
        layout.set_alignment(alignment, AlignmentOptions::default());
        layout.break_all_lines(Some(block.width));
        let mut typeset = Self {
            layout,
            faces: Vec::new(),
            glyphs: Vec::new(),
            lines: Vec::new(),
            letter_count: 0,
            word_count: 0,
        };
        typeset.collect(&block.text);
        typeset
    }

    /// Высота всех строк.
    pub fn height(&self) -> f32 {
        self.layout.height()
    }

    /// Место всего набранного; `None` — видимых букв нет.
    pub fn bounds(&self) -> Option<Rect> {
        self.lines
            .iter()
            .filter(|line| line.bounds.width() > 0.0)
            .map(|line| line.bounds)
            .reduce(|all, line| Rect {
                left: all.left.min(line.left),
                top: all.top.min(line.top),
                right: all.right.max(line.right),
                bottom: all.bottom.max(line.bottom),
            })
    }

    /// Перекладывает раскладку parley в плоский список знаков.
    fn collect(&mut self, text: &str) {
        // Буквы в порядке чтения: начало буквы в тексте → номера буквы и слова.
        let order = reading_order(text);
        let layout = self.layout.clone();
        for (line_index, line) in layout.lines().enumerate() {
            let metrics = *line.metrics();
            let start = metrics.offset + metrics.inline_min_coord;
            let range = line.text_range();
            self.lines.push(Line {
                range,
                bounds: Rect {
                    left: start,
                    top: metrics.content_block_min_coord,
                    right: start + metrics.advance - metrics.hanging_advance,
                    bottom: metrics.content_block_max_coord,
                },
                baseline: metrics.baseline,
            });
            let mut x = start;
            for run in line.runs() {
                let synthesis = run.synthesis();
                let face = Face {
                    font: run.font().clone(),
                    coords: run
                        .normalized_coords()
                        .iter()
                        .map(|at| at.to_bits())
                        .collect(),
                    skew_degrees: synthesis.skew().unwrap_or(0.0) as i32,
                    emboldened: synthesis.embolden(),
                };
                let face = self.face_number(face);
                for cluster in run.visual_clusters() {
                    let advance = cluster.advance();
                    // Лигатура продолжает букву, с которой началась.
                    let position = cluster.text_range().start;
                    let place = order
                        .partition_point(|letter| letter.start <= position)
                        .checked_sub(1)
                        .map(|index| &order[index]);
                    let brush = cluster.style().brush;
                    let mut pen = x;
                    for glyph in cluster.glyphs() {
                        let Some(place) = place.filter(|_| !cluster.is_space_or_nbsp()) else {
                            break;
                        };
                        self.letter_count = self.letter_count.max(place.letter + 1);
                        self.word_count = self.word_count.max(place.word + 1);
                        self.glyphs.push(PlacedGlyph {
                            face,
                            glyph: glyph.id,
                            x: pen + glyph.x,
                            baseline: metrics.baseline + glyph.y,
                            size: run.font_size(),
                            part: brush.checked_sub(1),
                            letter: place.letter,
                            word: place.word,
                            line: line_index,
                            left: x,
                            right: x + advance,
                        });
                        pen += glyph.advance;
                    }
                    x += advance;
                }
            }
        }
    }

    fn face_number(&mut self, face: Face) -> usize {
        match self.faces.iter().position(|known| *known == face) {
            Some(index) => index,
            None => {
                self.faces.push(face);
                self.faces.len() - 1
            }
        }
    }
}

fn properties(style: &LetterStyle, brush: usize) -> [StyleProperty<'_, usize>; 6] {
    [
        // Знаки, которых нет в нужном шрифте, как и весь отсутствующий шрифт, заменяет встроенный.
        StyleProperty::FontFamily(FontFamily::List(Cow::Owned(vec![
            FontFamilyName::named(&style.family),
            FontFamilyName::named(DEFAULT_FAMILY),
        ]))),
        StyleProperty::FontWeight(FontWeight::new(f32::from(style.weight))),
        StyleProperty::FontStyle(if style.italic {
            FontStyle::Italic
        } else {
            FontStyle::Normal
        }),
        StyleProperty::FontSize(style.size),
        StyleProperty::LetterSpacing(style.spacing),
        StyleProperty::Brush(brush),
    ]
}

/// Видимый знак текста с его номером и номером слова.
struct Letter {
    start: usize,
    letter: usize,
    word: usize,
}

fn reading_order(text: &str) -> Vec<Letter> {
    let mut letters = Vec::new();
    let mut words = 0;
    let mut inside_word = false;
    for (start, letter) in text.char_indices() {
        if letter.is_whitespace() {
            inside_word = false;
            continue;
        }
        if !inside_word {
            words += 1;
            inside_word = true;
        }
        letters.push(Letter {
            start,
            letter: letters.len(),
            word: words - 1,
        });
    }
    letters
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fonts;

    fn style(size: f32) -> LetterStyle {
        LetterStyle {
            family: DEFAULT_FAMILY.to_owned(),
            weight: 400,
            italic: false,
            size,
            spacing: 0.0,
        }
    }

    fn block(text: &str, width: f32) -> TextBlock {
        TextBlock {
            text: text.to_owned(),
            style: style(50.0),
            parts: Vec::new(),
            alignment: Alignment::Center,
            line_spacing: 1.0,
            width,
        }
    }

    #[test]
    fn a_long_title_is_wrapped_and_every_line_fits() {
        let set = Fonts::new().typeset(&block("Когда титр длиннее кадра, он переносится", 400.0));
        assert!(set.lines.len() >= 3);
        for line in &set.lines {
            assert!(
                line.bounds.left >= -0.5 && line.bounds.right <= 400.5,
                "{line:?}"
            );
            let middle = (line.bounds.left + line.bounds.right) / 2.0;
            assert!((middle - 200.0).abs() < 1.0, "строка посередине: {line:?}");
        }
        assert_eq!(set.word_count, 6);
    }

    #[test]
    fn a_word_longer_than_the_line_is_cut_instead_of_leaving_the_frame() {
        let set = Fonts::new().typeset(&block(&"щ".repeat(60), 300.0));
        assert!(set.lines.len() > 3);
        assert_eq!(set.letter_count, 60);
    }

    #[test]
    fn a_part_has_its_own_size_and_number() {
        let mut block = block("Мой титр", 1000.0);
        let range = "Мой ".len().."Мой титр".len();
        block.parts.push(StyledRange {
            range,
            style: style(100.0),
        });
        let set = Fonts::new().typeset(&block);
        let (first, last) = (set.glyphs[0], set.glyphs[set.glyphs.len() - 1]);
        assert_eq!((first.part, first.size), (None, 50.0));
        assert_eq!((last.part, last.size), (Some(0), 100.0));
        assert_eq!(first.baseline, last.baseline, "буквы стоят на одной линии");
        assert_eq!((last.letter, last.word), (6, 1));
    }

    #[test]
    fn an_unknown_font_is_replaced_by_the_built_in_one() {
        let mut lost = block("Титр", 1000.0);
        lost.style.family = "Нет такого шрифта".to_owned();
        let fonts = Fonts::new();
        let (lost, usual) = (fonts.typeset(&lost), fonts.typeset(&block("Титр", 1000.0)));
        assert_eq!(lost.glyphs, usual.glyphs);
        assert!(lost.faces == usual.faces);
    }
}
