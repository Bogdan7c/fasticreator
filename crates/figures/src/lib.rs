//! Геометрия фигур: из чисел получаются края, по которым рисует видеокарта.
//!
//! Всё считается от середины фигуры, ось Y направлена вниз. Готовые края не пересекаются сами с
//! собой: по одну сторону каждого отрезка фигура, по другую — пусто.
mod between;
mod edges;
mod figure;
mod fit;
mod line;
mod outlines;
mod run;
mod tip;
mod track;

pub use between::Between;
pub use edges::{Canvas, Edges, Segment, Traced, rings_of, silhouette, steps, trace};
pub use figure::Figure;
pub use line::{Cap, Dashes, Join, Line, Side, Step, reach};
pub use outlines::{Outlines, Piece, Rule};
pub use tip::Tip;
pub use track::{Knot, Track};

#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod outlines_tests;
