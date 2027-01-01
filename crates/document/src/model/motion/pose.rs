//! Поза: куда движение отклоняет картинку или часть титра от её обычного места.

/// Отклонение от обычного места. Доли считаются от своей меры: у титра это кегль, у картинки —
/// ширина и высота кадра проекта.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Сдвиг вправо и вниз, проценты.
    pub x: f32,
    pub y: f32,
    /// Проценты обычного размера.
    pub scale: f32,
    /// Градусы по часовой стрелке.
    pub rotation: f32,
    /// Ширина мягкого края, проценты.
    pub blur: f32,
    /// Проценты.
    pub opacity: f32,
    /// Какая часть линии фигуры нарисована, проценты.
    pub drawn: f32,
}

essence::essence! {
    struct Pose { x, y, scale, rotation, blur, opacity, drawn }
}

impl Pose {
    /// На своём месте.
    pub const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        scale: 100.0,
        rotation: 0.0,
        blur: 0.0,
        opacity: 100.0,
        drawn: 100.0,
    };

    /// На своём месте, но не видно.
    pub const HIDDEN: Self = Self {
        opacity: 0.0,
        ..Self::REST
    };

    /// Поза между этой (`share` = 0) и обычным местом (`share` = 1). Ход может ненадолго
    /// перелететь за единицу: так работает отскок.
    pub(super) fn towards_rest(self, share: f64) -> Self {
        let share = share as f32;
        let mix = |from: f32, to: f32| from + (to - from) * share;
        Self {
            x: mix(self.x, 0.0),
            y: mix(self.y, 0.0),
            scale: mix(self.scale, 100.0).max(0.0),
            rotation: mix(self.rotation, 0.0),
            blur: mix(self.blur, 0.0).max(0.0),
            opacity: mix(self.opacity, 100.0).clamp(0.0, 100.0),
            drawn: mix(self.drawn, 100.0).clamp(0.0, 100.0),
        }
    }

    /// Обе позы сразу. Порядок не важен: сдвиги складываются, размер и видимость умножаются.
    pub(super) fn with(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
            scale: self.scale * other.scale / 100.0,
            rotation: self.rotation + other.rotation,
            blur: self.blur + other.blur,
            opacity: self.opacity * other.opacity / 100.0,
            drawn: self.drawn * other.drawn / 100.0,
        }
    }
}
