//! Готовые места точки, вокруг которой клип растёт и вертится.
use super::{mask::MaskVector, project::LaidArea};

/// Угол, сторона или середина того, что у клипа видно. Вокруг неё он вертится, за неё держится текст.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PivotSpot {
    /// −1 — слева, 0 — посередине, 1 — справа.
    across: i8,
    /// −1 — сверху, 0 — посередине, 1 — снизу.
    down: i8,
}

essence::essence! {
    struct PivotSpot { across, down }
}

impl PivotSpot {
    /// Построчно, сверху вниз: так же они стоят на сетке выбора.
    pub const ALL: [Self; 9] = [
        Self::at(-1, -1),
        Self::at(0, -1),
        Self::at(1, -1),
        Self::at(-1, 0),
        Self::at(0, 0),
        Self::at(1, 0),
        Self::at(-1, 1),
        Self::at(0, 1),
        Self::at(1, 1),
    ];

    pub const LEFT: Self = Self::at(-1, 0);
    pub const CENTER: Self = Self::at(0, 0);
    pub const RIGHT: Self = Self::at(1, 0);

    /// Та же точка, но у верхнего края.
    #[must_use]
    pub const fn at_top(self) -> Self {
        Self::at(self.across, -1)
    }

    /// Точка из файла проекта. `None` — такой нет.
    pub fn restored([across, down]: [i8; 2]) -> Option<Self> {
        let known = |side| (-1..=1).contains(&side);
        (known(across) && known(down)).then(|| Self::at(across, down))
    }

    /// Стороны для файла проекта, см. [`PivotSpot::restored`].
    pub const fn sides(self) -> [i8; 2] {
        [self.across, self.down]
    }

    /// Доли ширины и высоты от левого верхнего угла.
    pub fn share(self) -> [f32; 2] {
        self.sides().map(|side| f32::from(side + 1) / 2.0)
    }

    const fn at(across: i8, down: i8) -> Self {
        Self { across, down }
    }

    pub const fn label(self) -> &'static str {
        match (self.across, self.down) {
            (-1, -1) => "Top left",
            (0, -1) => "Top",
            (1, -1) => "Top right",
            (-1, 0) => "Left",
            (1, 0) => "Right",
            (-1, 1) => "Bottom left",
            (0, 1) => "Bottom",
            (1, 1) => "Bottom right",
            _ => "Center",
        }
    }

    /// Место этой точки на прямоугольнике, который у клипа видно.
    pub fn within(self, area: &LaidArea) -> MaskVector {
        let half = area.size.times(0.5);
        let aside = MaskVector::new(
            f32::from(self.across) * half.x,
            f32::from(self.down) * half.y,
        );
        area.center.plus(aside)
    }
}
