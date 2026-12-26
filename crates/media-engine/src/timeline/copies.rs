//! Копии клипа глазами движка. Где они стоят, решает [`measure::copies`], а кто из тел физики везёт фигуру, по которой их
//! расставили, — отдельный вопрос: ответ на него лежит в видеопамяти.
use super::{GuideLead, Moment};
use measure::copies::CopiesLook;

/// Отвечает, как стоят копии в конкретный момент проекта.
pub trait CopiesSource: Send + Sync + std::fmt::Debug {
    fn copies_at(&self, at: Moment<'_>) -> CopiesLook;

    /// Кто в этот момент везёт фигуру из [`CopiesLook::arrangement`]. `None` — она стоит там, где её нарисовали.
    fn lead_at(&self, _at: Moment<'_>) -> Option<GuideLead> {
        None
    }
}
