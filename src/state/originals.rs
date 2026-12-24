//! Проверка по исходникам: отрезок, нарисованный так, как его увидит экспорт.
use crate::model::time::TimeRange;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OriginalsCheck {
    pub range: TimeRange,
    pub work: OriginalsWork,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OriginalsWork {
    /// Готовая доля отрезка. Кадр на паузе точен и без этого.
    Rendering(f32),
    Ready,
    /// Впрок не вышло: отрезок рисуется вживую и может идти рывками.
    Failed,
}
