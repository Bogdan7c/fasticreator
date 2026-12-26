//! Титр: что написано и как это выглядит. Размеры — в пикселях проекта.
use super::{Moment, Rgba, TextFall};
use crate::time::MediaTime;
use std::{borrow::Cow, ops::Range, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextAlignment {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextPlacement {
    /// Посреди кадра стоит эта точка текста, в долях его ширины и высоты. Она неподвижна, а текст растёт
    /// от неё.
    Held([f64; 2]),
    /// Субтитр у нижнего края рамки.
    Bottom,
}

impl TextPlacement {
    /// Заголовок по центру рамки.
    pub const MIDDLE: Self = Self::Held([0.5, 0.5]);
}

/// Начертание. Семейства, которого нет на компьютере, не бывает ошибкой: его заменяет
/// встроенный шрифт.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextFont {
    pub family: String,
    /// 400 — обычный, 700 — жирный.
    pub weight: u16,
    pub italic: bool,
}

impl Default for TextFont {
    fn default() -> Self {
        Self {
            family: lettering::DEFAULT_FAMILY.to_owned(),
            weight: 400,
            italic: false,
        }
    }
}

/// Часть текста со своим видом.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPart {
    /// Байты строки. Части идут по порядку и не накладываются.
    pub range: Range<usize>,
    pub font: TextFont,
    /// Размер относительно остального текста.
    pub size_ratio: f64,
    /// `None` — заливка общая со всем титром.
    pub color: Option<Rgba>,
}

#[derive(Clone, Debug)]
pub struct TextContent {
    pub text: String,
    pub font: TextFont,
    pub parts: Vec<TextPart>,
    pub alignment: TextAlignment,
    pub placement: TextPlacement,
    pub look: TextLooks,
    /// Движение букв; `None` — текст стоит на месте.
    pub motion: Option<Arc<dyn TextMotionSource>>,
    /// Когда на монтаже начинает звучать каждое слово, по порядку чтения. Слова разделяют
    /// пробелы и переносы. Пусто — текст никто не произносит.
    pub word_starts: Vec<MediaTime>,
    pub digits: Digits,
    /// Число в тексте бежит. `None` — текст не меняется.
    pub counting: Option<Arc<dyn TextCountingSource>>,
}

/// Какой ширины цифры.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Digits {
    /// Как их нарисовали в шрифте.
    #[default]
    AsDrawn,
    /// Все одинаковые: бегущее число не дрожит.
    Even,
}

/// Отвечает, что написано в титре, пока его число бежит.
pub trait TextCountingSource: Send + Sync + std::fmt::Debug {
    /// Текст и части с его байтами. `None` — в титре то, что написано.
    fn text_at(&self, at: Moment<'_>) -> Option<(String, Vec<TextPart>)>;
}

impl TextContent {
    /// Титр с тем текстом, который видно в момент `at`.
    pub fn shown_at(&self, at: Moment<'_>) -> Cow<'_, Self> {
        let shown = self.counting.as_deref().and_then(|count| count.text_at(at));
        shown.map_or(Cow::Borrowed(self), |(text, parts)| {
            Cow::Owned(Self {
                text,
                parts,
                counting: None,
                ..self.clone()
            })
        })
    }

    /// Номер слова, которое звучит в момент `at`. В паузе звучащим считается последнее сказанное:
    /// иначе выделение мигало бы между словами.
    pub fn spoken_word(&self, at: MediaTime) -> Option<usize> {
        let started = self.word_starts.partition_point(|start| *start <= at);
        started.checked_sub(1)
    }
}

/// Вид титра на всём клипе.
#[expect(
    clippy::large_enum_variant,
    reason = "титров в монтаже немного, а вид спрашивают на каждый кадр: лишний адрес в памяти дороже места"
)]
#[derive(Clone, Debug)]
pub enum TextLooks {
    Constant(TextLook),
    /// Ручки меняются со временем: значения спрашиваются на каждый момент.
    Animated(Arc<dyn TextLookSource>),
}

pub trait TextLookSource: Send + Sync + std::fmt::Debug {
    fn look_at(&self, at: Moment<'_>) -> TextLook;
}

/// Что движется как одно целое. Порядок — от мелкого к крупному.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextUnit {
    Letter,
    Word,
    Line,
    Whole,
}

/// Сколько в набранном титре частей каждого вида.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextCount {
    pub letters: usize,
    pub words: usize,
    pub lines: usize,
    /// Во сколько раз набор ужал буквы: движение меряют от их настоящего размера.
    pub scale: f64,
}

impl TextCount {
    pub const fn of(&self, unit: TextUnit) -> usize {
        match unit {
            TextUnit::Letter => self.letters,
            TextUnit::Word => self.words,
            TextUnit::Line => self.lines,
            TextUnit::Whole => 1,
        }
    }
}

/// Положение части текста относительно её обычного места.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPose {
    /// Сдвиг вправо и вниз.
    pub offset: [f64; 2],
    pub scale: f64,
    /// Во сколько раз часть ещё и шире своей высоты.
    pub stretch: f64,
    /// Точка, вокруг которой часть растёт и вертится, от середины кадра. `None` — своя середина.
    pub about: Option<[f64; 2]>,
    /// По часовой стрелке.
    pub rotation_degrees: f64,
    /// Ширина мягкого края.
    pub blur: f64,
    /// От 0 до 1.
    pub opacity: f64,
}

/// Позы всех частей одного вида.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitPoses {
    pub unit: TextUnit,
    pub poses: Vec<TextPose>,
}

pub trait TextMotionSource: Send + Sync + std::fmt::Debug {
    /// Позы в момент `at`. Пусто — текст стоит на месте.
    fn poses_at(&self, at: Moment<'_>, count: &TextCount) -> Vec<UnitPoses>;

    /// Части, которые ведёт физика. Согнутые стоят там, где велят сетки, а твёрдые уезжают оттуда, где их поставили
    /// позы. `None` — физика титр не трогает.
    fn fall_at(&self, _at: Moment<'_>, _count: &TextCount) -> Option<TextFall> {
        None
    }

    /// Самое сильное размытие неужатой буквы за всё движение: запас под него готовится один раз.
    fn most_blur(&self, at: Moment<'_>) -> f64;
}

impl TextLooks {
    pub fn at<'a>(&self, at: impl Into<Moment<'a>>) -> Cow<'_, TextLook> {
        match self {
            Self::Constant(look) => Cow::Borrowed(look),
            Self::Animated(source) => Cow::Owned(source.look_at(at.into())),
        }
    }
}

/// Сколько места у строк титра. Ширины — в долях ширины кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextRoom {
    /// Длинная строка переносится.
    Wrap { width: f64 },
    /// Буквы ужимаются, пока абзац не встанет в `lines` строк, но не меньше `least` от своего размера.
    Shrink {
        width: f64,
        least: f64,
        lines: usize,
    },
    /// Строка идёт, пока её не оборвёт человек.
    Free,
}

impl Default for TextRoom {
    /// Кадр без полей: вплотную к краю экрана текст плохо читается.
    fn default() -> Self {
        Self::Wrap { width: 0.9 }
    }
}

/// Вид титра в один момент.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextLook {
    /// Кегль. Если текст ужимают по месту, на экране он меньше.
    pub size: f64,
    pub room: TextRoom,
    /// Добавка к промежутку между буквами, в долях кегля.
    pub letter_spacing: f64,
    /// Множитель к обычной высоте строки шрифта.
    pub line_spacing: f64,
    pub fill: TextFill,
    /// Ширина мягкого края букв; ноль — край резкий.
    pub blur: f64,
    pub outline: Option<TextOutline>,
    pub glow: Option<TextGlow>,
    pub shadow: Option<TextShadow>,
    pub plate: Option<TextPlate>,
    pub spoken: Option<TextSpoken>,
}

impl TextLook {
    /// Ровная заливка без оформления.
    pub fn plain(size: f64, color: Rgba) -> Self {
        Self {
            size,
            room: TextRoom::default(),
            letter_spacing: 0.0,
            line_spacing: 1.0,
            fill: TextFill {
                color,
                gradient: None,
            },
            blur: 0.0,
            outline: None,
            glow: None,
            shadow: None,
            plate: None,
            spoken: None,
        }
    }

    /// Тот же вид у букв, ужатых в `scale` раз: обводка, тень и подложка остаются им по росту.
    #[must_use]
    pub fn scaled(mut self, scale: f64) -> Self {
        self.size *= scale;
        self.blur *= scale;
        if let Some(outline) = &mut self.outline {
            outline.width *= scale;
        }
        if let Some(glow) = &mut self.glow {
            glow.radius *= scale;
        }
        if let Some(shadow) = &mut self.shadow {
            shadow.offset = shadow.offset.map(|side| side * scale);
            shadow.blur *= scale;
        }
        let spoken = match &mut self.spoken {
            Some(TextSpoken::Plate(plate)) => Some(plate),
            Some(TextSpoken::Letters(_) | TextSpoken::Said(_)) | None => None,
        };
        for plate in self.plate.as_mut().into_iter().chain(spoken) {
            plate.padding *= scale;
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextFill {
    pub color: Rgba,
    pub gradient: Option<TextGradient>,
}

/// Плавный переход от цвета заливки ко второму цвету через весь текст.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextGradient {
    pub to: Rgba,
    /// 0 — слева направо, 90 — сверху вниз.
    pub angle_degrees: f64,
}

/// Обводка снаружи букв.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextOutline {
    pub color: Rgba,
    pub width: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextGlow {
    pub color: Rgba,
    pub radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextShadow {
    pub color: Rgba,
    /// Сдвиг вправо и вниз.
    pub offset: [f64; 2],
    pub blur: f64,
}

/// Подложка под текстом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPlate {
    pub color: Rgba,
    pub shape: PlateShape,
    /// Поля вокруг текста.
    pub padding: f64,
    /// 0 — острые углы, 1 — полностью круглые.
    pub roundness: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlateShape {
    /// Одна на весь текст.
    Block,
    /// Своя у каждой строки.
    Line,
    /// Своя у каждого слова.
    Word,
}

/// Как выделяется слово, которое сейчас звучит.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextSpoken {
    /// Буквы слова другого цвета.
    Letters(Rgba),
    /// Всё уже сказанное другого цвета, вместе со звучащим словом.
    Said(Rgba),
    /// Под словом своя подложка.
    Plate(TextPlate),
}

impl TextSpoken {
    /// Цвет букв слова `word`, пока звучит слово `now`. `None` — обычный.
    pub fn letters(&self, word: usize, now: usize) -> Option<Rgba> {
        match self {
            Self::Letters(color) => (word == now).then_some(*color),
            Self::Said(color) => (word <= now).then_some(*color),
            Self::Plate(_) => None,
        }
    }
}
