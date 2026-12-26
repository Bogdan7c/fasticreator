//! Клип, который ведёт физика. Где стоят тела, знает только видеокарта: отсюда к ней идёт поза, а не места.
use super::{Moment, Posture, TextCount, TextUnit, VisualClip};

/// Что физика делает с картинкой клипа.
#[derive(Clone, Debug, PartialEq)]
pub enum FallLook {
    /// Мнёт её: вместо своего места клип лежит на сетках. `shading` — сколько света и тени достаётся складкам, ноль —
    /// ровный цвет.
    Bent { posture: Posture, shading: f32 },
    /// Уносит целой, а от удара разбивает. `edges` — насколько видно грани осколков, ноль — не видно вовсе.
    Broken { posture: Posture, edges: f32 },
    /// Уносит целиком. `part` — за каким телом позы клип едет; место клипа при этом то, где его отпустили.
    Rigid { posture: Posture, part: usize },
    /// Ведёт саму линию: верёвку по узелкам, пружину витками между концами.
    Line(BentLine),
}

/// Линия, которую ведёт физика.
#[derive(Clone, Debug, PartialEq)]
pub struct BentLine {
    pub posture: Posture,
    /// Строки перевода точки кадра в точку клипа.
    pub to_clip: [[f32; 3]; 2],
    /// `None` — верёвка.
    pub coils: Option<Coils>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coils {
    pub count: u32,
    /// Ширина витка в точках клипа.
    pub width: f32,
}

/// Ответ физики на один момент.
#[derive(Clone, Debug, PartialEq)]
pub struct Fall {
    pub look: FallLook,
    /// Быстрее этого, в пикселях проекта в секунду, не движется ни одна точка картинки: по этому числу смаз решает,
    /// сколько мест складывать.
    pub pace: f64,
}

impl FallLook {
    /// Ставит ли физика саму картинку по частям: тогда вид клипа на его месте не нужен.
    pub(crate) const fn is_in_parts(&self) -> bool {
        matches!(self, Self::Bent { .. } | Self::Broken { .. })
    }
}

impl Fall {
    /// Ход линии, если физика ведёт её.
    pub(crate) fn line(&self) -> Option<&BentLine> {
        match &self.look {
            FallLook::Line(line) => Some(line),
            FallLook::Bent { .. } | FallLook::Broken { .. } | FallLook::Rigid { .. } => None,
        }
    }
}

/// Отвечает, что физика делает с клипом. `None` — клип стоит сам.
pub trait FallSource: Send + Sync + std::fmt::Debug {
    fn fall_at(&self, at: Moment<'_>) -> Option<Fall>;
}

/// Части титра, которые ведёт физика: согнутые или твёрдые.
#[derive(Clone, Debug, PartialEq)]
pub struct TextFall {
    pub unit: TextUnit,
    pub posture: Posture,
    /// То же, что у [`Fall::pace`].
    pub pace: f64,
}

impl TextFall {
    /// Не больше ли у позы частей, чем у титра: чужие тела на его буквы не ложатся. Меньше бывает: у последних частей может
    /// не быть тела.
    pub(crate) fn fits(&self, count: &TextCount) -> bool {
        self.posture.skeleton.parts() <= count.of(self.unit)
    }
}

impl VisualClip {
    pub(crate) fn fall_at(&self, at: Moment<'_>) -> Option<Fall> {
        self.fall.as_ref()?.fall_at(at)
    }
}
