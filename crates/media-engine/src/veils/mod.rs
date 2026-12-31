//! Накидка: что в каждом кадре закрывает поверхность, на которой лежит клип.
//!
//! Поверхность распрямляют по найденным углам, и в таком виде она стоит неподвижно, как бы ни
//! ходила камера. Тогда всё просто: какой точка бывает чаще всего, такая она сама по себе, а
//! заметно другая — это рука или прохожий. Нейросеть для этого не нужна.
//!
//! Предел способа: место, которое открывали меньше четверти времени, узнать не по чему, а
//! поверхность, которая меняется сама (включённый экран), неотличима от закрытой.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `flat` | Распрямлённый вид на видеокарте: чистая поверхность и отличия от неё |
//! | `optics` | Мягкость кадра и выдержка: чтобы клип размывался вместе с ним |
//! | `cover` | Из карты отличий — ровное пятно без дыр и сора |
//! | `shelf` | Готовые накидки на диске |
//! | `making` | Вся накидка от начала до конца: по просьбе службы и сразу все, для экспорта |
mod cover;
#[cfg(test)]
mod damage_tests;
#[cfg(test)]
mod filming_tests;
mod flat;
mod making;
mod optics;
mod shelf;
#[cfg(test)]
mod tests;

pub use making::{NotMade, cover_up, make_now};
#[cfg(test)]
pub(crate) use shelf::OpenVeil;
pub(crate) use shelf::{Laid, laid_on, tidy};

use projection::{Projection, Quad};

/// Файл, который решает, как выглядит клип над поверхностью. `None` — её ещё не смотрели.
pub(crate) fn settled_file(veil: &crate::timeline::Veil) -> Option<std::path::PathBuf> {
    shelf::settled_file(veil)
}

/// Точек по стороне распрямлённого вида.
pub(crate) const SIDE: usize = 512;
const POINTS: usize = SIDE * SIDE;
/// Клеток света по стороне вида.
pub(crate) const CELLS: usize = 16;
/// Поле вокруг поверхности: клип может выступать за её углы. Доля стороны всего вида.
const MARGIN: f64 = 0.2;

/// Углы поверхности → углы всего вида вместе с полем. `None` — поле уходит за горизонт.
pub(crate) fn whole_view(surface: &Quad) -> Option<Quad> {
    let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    let around = MARGIN / (1.0 - 2.0 * MARGIN);
    let view = square.map(|corner| corner.map(|side| side + (side - 0.5).signum() * around));
    Projection::between(&square, surface)?.apply_quad(&view)
}
