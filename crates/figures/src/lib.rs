//! Геометрия фигур: из чисел получаются края, по которым рисует видеокарта.
//!
//! Всё считается от середины фигуры, ось Y направлена вниз. Готовые края не пересекаются сами с
//! собой: по одну сторону каждого отрезка фигура, по другую — пусто.
mod edges;
mod figure;
mod line;
mod run;
mod tip;
mod track;

pub use edges::{Canvas, Edges, Segment, Traced, steps, trace};
pub use figure::Figure;
pub use line::{Cap, Dashes, Join, Line, Side, Step, reach};
pub use tip::Tip;
pub use track::{Knot, Track};

#[cfg(test)]
mod line_tests;
