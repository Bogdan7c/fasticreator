//! «Стоит рядом»: место клипа отсчитано от края соседа. Сосед вырос — клип отодвинулся.
//!
//! Из таких связей складываются ряд и столбик. Отдельного контейнера для них нет: первый клип стоит сам,
//! следующий — за ним, и так до конца.
use super::{ids::ClipId, mask::MaskVector, project::LaidArea};
use crate::model::weight::weighs;

/// С какой стороны соседа стоит клип.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Below,
    Above,
    RightOf,
    LeftOf,
}

essence::essence! {
    enum Side { Below, Above, RightOf, LeftOf }
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Below, Self::Above, Self::RightOf, Self::LeftOf];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Below => "Below",
            Self::Above => "Above",
            Self::RightOf => "Right",
            Self::LeftOf => "Left",
        }
    }

    /// Просвет между соседом `their` и клипом `mine`, если клип стоит с этой стороны.
    pub fn gap_between(self, their: &LaidArea, mine: &LaidArea) -> f32 {
        let halves = their.size.plus(mine.size).times(0.5);
        let away = mine.center.minus(their.center);
        match self {
            Self::Below => away.y - halves.y,
            Self::Above => -away.y - halves.y,
            Self::RightOf => away.x - halves.x,
            Self::LeftOf => -away.x - halves.x,
        }
    }

    /// Куда сдвигается клип, когда просвет растёт.
    const fn outward(self) -> MaskVector {
        match self {
            Self::Below => MaskVector::new(0.0, 1.0),
            Self::Above => MaskVector::new(0.0, -1.0),
            Self::RightOf => MaskVector::new(1.0, 0.0),
            Self::LeftOf => MaskVector::new(-1.0, 0.0),
        }
    }
}

/// За кем стоит клип.
#[derive(Debug, Clone, PartialEq)]
pub struct Beside {
    /// Сосед; разрезанный — всеми своими кусками. Пустым список не бывает.
    pub pieces: Vec<ClipId>,
    pub side: Side,
    /// Просвет в точках проекта. Отрицательный — внахлёст.
    pub gap: f32,
}

essence::essence! {
    struct Beside { pieces, side, gap }
}

/// Дальше этого просвет не разводят: клип ушёл бы за любой кадр.
pub const GAP_LIMIT: f32 = 10_000.0;

impl Beside {
    /// На сколько сдвинуть клип, чтобы просвет стал таким, как просили. Поперёк клип стоит, где стоял.
    pub fn shift(&self, their: &LaidArea, mine: &LaidArea) -> MaskVector {
        let gap = self.side.gap_between(their, mine);
        self.side.outward().times(self.gap - gap)
    }
}

weighs!(Beside {
    heap: [],
    lists: [pieces],
    plain: [side, gap],
    shared: [],
});
