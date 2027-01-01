//! Виды фигур и описания их ручек.
use property::{Id, Knob, description};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Polygon,
    Star,
    Line,
    /// Та же линия, но с остриём.
    Arrow,
    Callout,
    /// Путь пера: точки ставят рукой.
    Path,
    /// Готовые контуры из файла. Плитки у такой фигуры нет: взять её неоткуда, кроме файла.
    Drawing,
}

essence::essence! {
    enum ShapeKind { Rectangle, Ellipse, Polygon, Star, Line, Arrow, Callout, Path, Drawing }
}

/// Из чего состоит фигура.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapeBuild {
    /// Ширина и высота.
    Box,
    /// Два конца и изгиб.
    Line,
    /// Свои точки.
    Path,
}

/// Ручки каждого вида в порядке [`ShapeKind::KNOWN`].
static KNOBS: LazyLock<[Vec<Knob>; ShapeKind::KNOWN.len()]> =
    LazyLock::new(|| ShapeKind::KNOWN.map(described));

const FORM: &str = include_str!("knobs/form.toml");
const POINTS: &str = include_str!("knobs/points.toml");
const FILL: &str = include_str!("knobs/fill.toml");
const FILL_NONE: &str = include_str!("knobs/fill_none.toml");
const WIDE: &str = include_str!("knobs/size_wide.toml");
const EVEN: &str = include_str!("knobs/size_even.toml");
const PADDING: &str = include_str!("knobs/padding.toml");
const RECTANGLE: &str = include_str!("knobs/rectangle.toml");
const ELLIPSE: &str = include_str!("knobs/ellipse.toml");
const POLYGON: &str = include_str!("knobs/polygon.toml");
const STAR: &str = include_str!("knobs/star.toml");
const CALLOUT: &str = include_str!("knobs/callout.toml");
const OUTLINE: &str = include_str!("knobs/outline.toml");
const OUTLINE_ENDS: &str = include_str!("knobs/outline_ends.toml");
const OUTLINE_DASHES: &str = include_str!("knobs/outline_dashes.toml");
const LINE: &str = include_str!("knobs/line.toml");
const DASHES: &str = include_str!("knobs/dashes.toml");
const TAPER: &str = include_str!("knobs/taper.toml");
const TIPS_PLAIN: &str = include_str!("knobs/tips_plain.toml");
const TIPS_ARROW: &str = include_str!("knobs/tips_arrow.toml");
const ENDS: &str = include_str!("knobs/ends.toml");
const CLOSED: &str = include_str!("knobs/closed.toml");

impl ShapeKind {
    /// Все виды, какие бывают в проекте.
    const KNOWN: [Self; 9] = [
        Self::Rectangle,
        Self::Ellipse,
        Self::Polygon,
        Self::Star,
        Self::Line,
        Self::Arrow,
        Self::Callout,
        Self::Path,
        Self::Drawing,
    ];

    /// Порядок плиток на вкладке.
    pub const ALL: [Self; 8] = [
        Self::Rectangle,
        Self::Ellipse,
        Self::Polygon,
        Self::Star,
        Self::Line,
        Self::Arrow,
        Self::Callout,
        Self::Path,
    ];

    /// Может ли фигура облегать текст.
    pub const fn holds_text(self) -> bool {
        matches!(self, Self::Rectangle | Self::Ellipse | Self::Callout)
    }

    pub const fn build(self) -> ShapeBuild {
        match self {
            Self::Rectangle
            | Self::Ellipse
            | Self::Polygon
            | Self::Star
            | Self::Callout
            | Self::Drawing => ShapeBuild::Box,
            Self::Line | Self::Arrow => ShapeBuild::Line,
            Self::Path => ShapeBuild::Path,
        }
    }

    /// Чем эта фигура может стать, не потеряв себя: прямоугольнику неоткуда взять точки пути.
    pub fn relatives(self) -> impl Iterator<Item = Self> {
        let is_relative = move |other: &Self| self.is_relative_of(*other);
        Self::KNOWN.into_iter().filter(is_relative)
    }

    /// Контуры из файла ни во что не превращаются: вернуть их было бы неоткуда.
    pub fn is_relative_of(self, other: Self) -> bool {
        let is_drawn = |kind: Self| kind == Self::Drawing;
        self.build() == other.build() && is_drawn(self) == is_drawn(other)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::Callout => "Callout",
            Self::Path => "Pen",
            Self::Drawing => "Drawing",
        }
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют фигуру.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rectangle => "rectangle",
            Self::Ellipse => "ellipse",
            Self::Polygon => "polygon",
            Self::Star => "star",
            Self::Line => "line",
            Self::Arrow => "arrow",
            Self::Callout => "callout",
            Self::Path => "path",
            Self::Drawing => "drawing",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::KNOWN.into_iter().find(|kind| kind.key() == key)
    }

    /// Ручки в порядке показа.
    pub fn knobs(self) -> &'static [Knob] {
        &KNOBS[self as usize]
    }

    pub fn knob(self, key: Id) -> Option<&'static Knob> {
        self.knobs().iter().find(|knob| knob.id() == key)
    }

    /// Описания ручек по порядку. У фигуры сначала вид и цвет — его меняют чаще всего, — потом размер, своё
    /// и обводка; у линии — она сама.
    const fn texts(self) -> &'static [&'static str] {
        match self {
            Self::Rectangle => &[
                FORM,
                FILL,
                WIDE,
                PADDING,
                RECTANGLE,
                OUTLINE,
                OUTLINE_DASHES,
            ],
            Self::Ellipse => &[FORM, FILL, EVEN, PADDING, ELLIPSE, OUTLINE, OUTLINE_DASHES],
            Self::Polygon => &[FORM, FILL, EVEN, POLYGON, OUTLINE, OUTLINE_DASHES],
            Self::Star => &[FORM, FILL, EVEN, STAR, OUTLINE, OUTLINE_DASHES],
            Self::Callout => &[FORM, FILL, WIDE, PADDING, CALLOUT, OUTLINE, OUTLINE_DASHES],
            Self::Line => &[LINE, DASHES, TAPER, TIPS_PLAIN, ENDS],
            Self::Arrow => &[LINE, DASHES, TAPER, TIPS_ARROW, ENDS],
            Self::Path => &[POINTS, FILL_NONE, LINE, DASHES, TAPER, TIPS_PLAIN, CLOSED],
            Self::Drawing => &[FILL, WIDE, OUTLINE, OUTLINE_ENDS, OUTLINE_DASHES],
        }
    }
}

fn described(kind: ShapeKind) -> Vec<Knob> {
    // Условия показа ссылаются на ручки выше, в том числе из соседних описаний: читают их вместе.
    let text = kind.texts().join("\n");
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let knobs = description::read_list(&text).expect("ручки фигуры описаны верно");
    knobs
}
