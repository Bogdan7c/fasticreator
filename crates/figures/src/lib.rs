//! Геометрия фигур: из чисел получаются края, по которым рисует видеокарта.
//!
//! Всё считается от середины фигуры, ось Y направлена вниз. Готовые края не пересекаются сами с
//! собой: по одну сторону каждого отрезка фигура, по другую — пусто.
mod edges;
mod figure;
mod line;

pub use edges::{Canvas, Edges, Segment, Traced, trace};
pub use figure::Figure;
pub use line::{Join, Line, Side, reach};
