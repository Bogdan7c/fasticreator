//! Рисунок из файла, разобранный на детали.
use figures::Piece;
use std::collections::BTreeSet;

/// Красный, зелёный, синий и непрозрачность, как их пишут в файле: от нуля до единицы.
pub type Color = [f32; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Ширина и высота листа в единицах файла.
    pub size: [f64; 2],
    /// Снизу вверх. Места — от левого верхнего угла листа.
    pub parts: Vec<Part>,
    /// Что в файле есть, а в рисунок не попало.
    pub skipped: BTreeSet<Skipped>,
    /// Шрифты, которых на компьютере нет: их надписи набраны другими.
    pub replaced_fonts: BTreeSet<String>,
}

/// Одна деталь: всё, что покрашено одинаково и зовётся одним именем.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Единственное в рисунке.
    pub name: String,
    pub pieces: Vec<Piece>,
    pub fill: Option<Paint>,
    pub line: Option<Line>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Color(Color),
    Gradient { stops: Vec<Stop>, course: Course },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stop {
    /// Доля пути, от нуля до единицы.
    pub at: f32,
    pub color: Color,
}

/// Куда идёт градиент. Места — в единицах листа.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Course {
    Line { from: [f64; 2], to: [f64; 2] },
    Circle { center: [f64; 2], radius: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub paint: Paint,
    pub width: f64,
    pub join: Join,
    pub cap: Cap,
    /// Чередование черты и пропуска. Пусто — линия сплошная.
    pub dashes: Vec<f64>,
    pub dash_shift: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Sharp,
    Round,
    Cut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Flat,
    Round,
    Square,
}

/// То, чего наши фигуры не умеют. Порядок — в каком об этом говорят человеку.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Skipped {
    /// Надпись, для букв которой не нашлось ни одного шрифта.
    Text,
    Pictures,
    Effects,
    Masks,
    Patterns,
    /// Градиент, чья середина не посередине детали.
    Gradients,
    Blending,
    Movement,
    Scripts,
}
