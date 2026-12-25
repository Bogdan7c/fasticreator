//! Виды фигур и описания их ручек.
use property::{Id, Knob, description};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShapeKind {
    Rectangle,
    Ellipse,
    Polygon,
    Star,
    Callout,
}

/// Ручки каждого вида в порядке [`ShapeKind::ALL`].
static KNOBS: LazyLock<[Vec<Knob>; 5]> = LazyLock::new(|| ShapeKind::ALL.map(described));

const FILL: &str = include_str!("knobs/fill.toml");
const WIDE: &str = include_str!("knobs/size_wide.toml");
const EVEN: &str = include_str!("knobs/size_even.toml");
const OUTLINE: &str = include_str!("knobs/outline.toml");

impl ShapeKind {
    /// Порядок плиток на вкладке.
    pub const ALL: [Self; 5] = [
        Self::Rectangle,
        Self::Ellipse,
        Self::Polygon,
        Self::Star,
        Self::Callout,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Rectangle => "Rectangle",
            Self::Ellipse => "Ellipse",
            Self::Polygon => "Polygon",
            Self::Star => "Star",
            Self::Callout => "Callout",
        }
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют фигуру.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rectangle => "rectangle",
            Self::Ellipse => "ellipse",
            Self::Polygon => "polygon",
            Self::Star => "star",
            Self::Callout => "callout",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }

    /// Ручки в порядке показа.
    pub fn knobs(self) -> &'static [Knob] {
        &KNOBS[self as usize]
    }

    pub fn knob(self, key: Id) -> Option<&'static Knob> {
        self.knobs().iter().find(|knob| knob.id() == key)
    }

    const fn own_text(self) -> &'static str {
        match self {
            Self::Rectangle => include_str!("knobs/rectangle.toml"),
            Self::Ellipse => include_str!("knobs/ellipse.toml"),
            Self::Polygon => include_str!("knobs/polygon.toml"),
            Self::Star => include_str!("knobs/star.toml"),
            Self::Callout => include_str!("knobs/callout.toml"),
        }
    }
}

/// Сначала цвет — его меняют чаще всего, — потом размер, своё и обводка.
fn described(kind: ShapeKind) -> Vec<Knob> {
    let size = match kind {
        ShapeKind::Rectangle | ShapeKind::Callout => WIDE,
        ShapeKind::Ellipse | ShapeKind::Polygon | ShapeKind::Star => EVEN,
    };
    let texts = [FILL, size, kind.own_text(), OUTLINE];
    let lists = texts.into_iter().flat_map(|text| {
        #[expect(
            clippy::expect_used,
            reason = "описание встроено в программу и проверено тестом"
        )]
        let knobs = description::read_list(text).expect("ручки фигуры описаны верно");
        knobs
    });
    lists.collect()
}
