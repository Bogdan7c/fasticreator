//! Расстановка букв: переносы, выравнивание и место каждого знака.
use crate::{
    fonts::DEFAULT_FAMILY,
    room::{Room, squeeze},
};
use parley::{
    AlignmentOptions, Cluster, FontContext, FontData, FontFamily, FontFamilyName, FontStyle,
    FontWeight, Layout, LayoutContext, LineHeight, OverflowWrap, StyleProperty,
};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, NormalizedCoord, Size},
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
    pub room: Room,
    pub digits: Digits,
}

/// Какой ширины цифры.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Digits {
    /// Как их нарисовали в шрифте.
    #[default]
    AsDrawn,
    /// Все одинаковые, если шрифт это умеет.
    Even,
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

/// Высота заглавной у обычного шрифта, в долях кегля: на случай файла, который не читается.
const USUAL_CAPITAL: f32 = 0.7;
/// Утолщение каждого края в долях кегля. Столько же добавляет FreeType.
const SWELL: f32 = 1.0 / 48.0;

impl Face {
    /// Высота заглавной буквы в долях кегля. Шрифт без заглавных отвечает высотой своих знаков.
    fn cap_height(&self) -> f32 {
        let Ok(font) = FontRef::from_index(self.font.data.as_ref(), self.font.index) else {
            return USUAL_CAPITAL;
        };
        let coords: Vec<_> = self
            .coords
            .iter()
            .copied()
            .map(NormalizedCoord::from_bits)
            .collect();
        let metrics = font.metrics(Size::new(1.0), LocationRef::new(&coords));
        let capital = metrics.cap_height.filter(|height| *height > 0.0);
        capital.unwrap_or(metrics.ascent)
    }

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

/// Набранный текст. Начало координат — левый верхний угол полосы шириной [`Typeset::column`].
#[derive(Clone)]
pub struct Typeset {
    pub(crate) layout: Layout<usize>,
    pub faces: Vec<Face>,
    pub glyphs: Vec<PlacedGlyph>,
    pub lines: Vec<Line>,
    pub letter_count: usize,
    pub word_count: usize,
    column: f32,
    scale: f32,
}

/// Кисть parley — номер части плюс один; ноль — основной стиль.
const MAIN_STYLE: usize = 0;

/// Запас на округление: строка, набранная ровно по своей ширине, не должна перенестись.
const ROUNDING: f32 = 0.01;

/// Набирает строки не шире `width`. `long_words` — резать ли слово, которое длиннее строки.
fn lay(
    fonts: &mut FontContext,
    scratch: &mut LayoutContext<usize>,
    block: &TextBlock,
    width: f32,
    long_words: OverflowWrap,
) -> Layout<usize> {
    // Соседние пиксели при наборе не важны: титр рисуется в любом масштабе.
    let quantize = false;
    let mut builder = scratch.ranged_builder(fonts, &block.text, 1.0, quantize);
    for property in properties(&block.style, MAIN_STYLE) {
        builder.push_default(property);
    }
    builder.push_default(StyleProperty::LineHeight(LineHeight::MetricsRelative(
        block.line_spacing,
    )));
    builder.push_default(StyleProperty::OverflowWrap(long_words));
    if block.digits == Digits::Even {
        builder.push_default(StyleProperty::FontFeatures("\"tnum\" 1".into()));
    }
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
    layout.break_all_lines(Some(width));
    layout
}

/// Влезли ли все строки: ни одна не шире `width`, и в каждом абзаце их не больше `lines`.
fn fits(layout: &Layout<usize>, text: &str, width: f32, lines: usize) -> bool {
    let mut paragraph = (0, 0);
    layout.lines().all(|line| {
        let metrics = line.metrics();
        let start = line.text_range().start;
        let number = text[..start].matches('\n').count();
        paragraph = match paragraph {
            (known, count) if known == number => (known, count + 1),
            _ => (number, 1),
        };
        let long = metrics.advance - metrics.hanging_advance > width + ROUNDING;
        !long && paragraph.1 <= lines.max(1)
    })
}

impl Typeset {
    pub(crate) fn new(
        fonts: &mut FontContext,
        scratch: &mut LayoutContext<usize>,
        block: &TextBlock,
    ) -> Self {
        let (layout, column, scale) = match block.room {
            Room::Wrap(width) => (
                lay(fonts, scratch, block, width, OverflowWrap::Anywhere),
                width,
                1.0,
            ),
            Room::Shrink {
                width,
                least,
                lines,
            } => {
                let scale = squeeze(least, |scale| {
                    // Слово, которое пришлось бы резать, ещё не влезло.
                    let smaller = block.squeezed(scale);
                    let layout = lay(
                        fonts,
                        scratch,
                        &smaller,
                        width + ROUNDING,
                        OverflowWrap::Normal,
                    );
                    fits(&layout, &block.text, width, lines)
                });
                let smaller = block.squeezed(scale);
                (
                    lay(
                        fonts,
                        scratch,
                        &smaller,
                        width + ROUNDING,
                        OverflowWrap::Anywhere,
                    ),
                    width,
                    scale,
                )
            }
            Room::Free => {
                let mut layout = lay(fonts, scratch, block, f32::MAX, OverflowWrap::Anywhere);
                // Выравнивать строки в бесконечной полосе не по чему: её шириной станет самая длинная.
                let widest = layout.lines().map(|line| line.metrics().advance);
                let widest = widest.fold(0.0, f32::max) + ROUNDING;
                layout.break_all_lines(Some(widest));
                (layout, widest, 1.0)
            }
        };
        let mut typeset = Self {
            layout,
            faces: Vec::new(),
            glyphs: Vec::new(),
            lines: Vec::new(),
            letter_count: 0,
            word_count: 0,
            column,
            scale,
        };
        typeset.collect(&block.text);
        typeset
    }

    /// Ширина полосы, в которой стоят строки.
    pub const fn column(&self) -> f32 {
        self.column
    }

    /// Во сколько раз буквы меньше, чем просили.
    pub const fn scale(&self) -> f32 {
        self.scale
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

    /// Место букв на глаз: от верха заглавных первой строки до опорной линии последней. Хвосты вроде
    /// «р» и «у» сюда не входят: по этому месту подложку ставят вокруг текста. `None` — букв нет.
    pub fn letter_box(&self) -> Option<Rect> {
        let whole = self.bounds()?;
        let heights: Vec<f32> = self.faces.iter().map(Face::cap_height).collect();
        let extent = |glyph: &PlacedGlyph| {
            let top = glyph.baseline - heights[glyph.face] * glyph.size;
            (top, glyph.baseline)
        };
        let (top, bottom) = self
            .glyphs
            .iter()
            .map(extent)
            .reduce(|all, one| (all.0.min(one.0), all.1.max(one.1)))?;
        Some(Rect {
            top,
            bottom,
            ..whole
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
                let mut ligature = Ligature::default();
                for cluster in run.visual_clusters() {
                    let advance = cluster.advance();
                    let first_glyph = self.glyphs.len();
                    // Лигатура продолжает букву, с которой началась.
                    let position = cluster.text_range().start;
                    let place = order
                        .partition_point(|letter| letter.start <= position)
                        .checked_sub(1)
                        .map(|index| &order[index]);
                    let brush = cluster.style().brush;
                    let mut pen = x;
                    for glyph in cluster.glyphs() {
                        let Some(place) = place.filter(|_| !is_blank(&text[cluster.text_range()]))
                        else {
                            break;
                        };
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
                    let glyphs = first_glyph..self.glyphs.len();
                    if let Some((glyphs, [left, right])) =
                        ligature.follow(&cluster, glyphs, [x, x + advance])
                    {
                        for glyph in &mut self.glyphs[glyphs] {
                            (glyph.left, glyph.right) = (left, right);
                        }
                    }
                    x += advance;
                }
            }
        }
        self.count_visible();
    }

    /// Нумерует буквы так, как их видно. Знак из нескольких кодов и слитные буквы — одно целое:
    /// иначе печатание по буквам на них запиналось бы.
    fn count_visible(&mut self) {
        let mut letters: Vec<usize> = self.glyphs.iter().map(|glyph| glyph.letter).collect();
        letters.sort_unstable();
        letters.dedup();
        for glyph in &mut self.glyphs {
            glyph.letter = letters.partition_point(|letter| *letter < glyph.letter);
        }
        self.letter_count = letters.len();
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

/// Пробелы, табуляция и прочие знаки, у которых в шрифте вместо буквы пустая рамка.
fn is_blank(letters: &str) -> bool {
    letters
        .chars()
        .all(|letter| letter.is_whitespace() || letter.is_control())
}

/// Слитные буквы: знак один и записан у первой из них, а место занимают все.
#[derive(Default)]
struct Ligature {
    /// Знаки в общем списке. Справа налево продолжение встречается раньше начала.
    glyphs: Option<Range<usize>>,
    place: Option<[f32; 2]>,
}

impl Ligature {
    /// Учитывает следующую букву строки. Отдаёт знаки слитной буквы и всё её место.
    fn follow(
        &mut self,
        cluster: &Cluster<'_, usize>,
        glyphs: Range<usize>,
        [left, right]: [f32; 2],
    ) -> Option<(Range<usize>, [f32; 2])> {
        let starts = cluster.is_ligature_start();
        if !starts && !cluster.is_ligature_continuation() {
            *self = Self::default();
            return None;
        }
        // В привычном письме начало открывает новую слитную букву, справа налево — закрывает.
        if starts && !cluster.is_rtl() {
            *self = Self::default();
        }
        let place = self
            .place
            .map_or([left, right], |[from, to]| [from.min(left), to.max(right)]);
        self.place = Some(place);
        if starts {
            self.glyphs = Some(glyphs);
        }
        let found = self.glyphs.clone().map(|glyphs| (glyphs, place));
        if starts && cluster.is_rtl() {
            *self = Self::default();
        }
        found
    }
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
            room: Room::Wrap(width),
            digits: Digits::AsDrawn,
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
    /// Знак из нескольких кодов виден как один, поэтому и появляется одним шагом.
    #[test]
    fn letters_are_counted_the_way_they_are_seen() {
        let fonts = Fonts::new();
        for (text, letters) in [
            ("a👨\u{200d}👩\u{200d}👧b", 3),
            ("a🇺🇦b", 3),
            ("a👍🏽b", 3),
            ("e\u{301}ж", 2),
            ("и\u{306} к", 2),
        ] {
            let set = fonts.typeset(&block(text, 1000.0));
            assert_eq!(set.letter_count, letters, "{text}");
            let mut seen: Vec<usize> = set.glyphs.iter().map(|glyph| glyph.letter).collect();
            seen.dedup();
            assert_eq!(seen, (0..letters).collect::<Vec<_>>(), "{text}");
        }
    }

    #[test]
    fn a_tab_is_an_empty_place_and_not_a_box() {
        let set = Fonts::new().typeset(&block("а\tб\u{2003}в", 1000.0));
        assert_eq!(
            (set.glyphs.len(), set.letter_count, set.word_count),
            (3, 3, 3)
        );
    }

    /// Слитная буква занимает место всех своих частей: иначе подложка слова её обрежет.
    #[test]
    fn a_ligature_owns_the_place_of_all_its_letters() {
        let fonts = Fonts::new();
        for (family, text, letters) in [
            ("DejaVu Sans", "fi", 1),
            ("DejaVu Sans", "affix", 3),
            ("DejaVu Sans", "\u{644}\u{627}", 1),
        ] {
            if !fonts.has_family(family) {
                // Мимо захвата libtest: прогон соберёт такие строки в список «НЕ ПРОВЕРЕНО».
                std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!("НЕ ПРОВЕРЕНО: лигатура «{text}» — в системе нет {family}\n"),
                )
                .expect("поток ошибок открыт");
                continue;
            }
            let mut block = block(text, 1000.0);
            block.style.family = family.to_owned();
            let set = fonts.typeset(&block);
            assert_eq!(set.letter_count, letters, "{text}");
            let sides = |side: fn(&PlacedGlyph) -> f32| set.glyphs.iter().map(side);
            let left = sides(|glyph| glyph.left).fold(f32::MAX, f32::min);
            let right = sides(|glyph| glyph.right).fold(f32::MIN, f32::max);
            let line = set.lines[0].bounds;
            assert!(
                (left - line.left).abs() < 0.1 && (right - line.right).abs() < 0.1,
                "{text}: {left}..{right} в {line:?}"
            );
        }
    }
}
