//! Гибкая картинка: сетка узелков, которую посчитала физика, и то, как на неё ложатся складки.
use super::{Moment, TextCount, TextUnit, VisualClip};
use std::sync::Arc;

/// Прямоугольник картинки и место каждого его узелка.
#[derive(Clone, Debug, PartialEq)]
pub struct KnotMesh {
    /// Узелков в ряду. Не меньше двух.
    pub columns: usize,
    /// Левый верхний и правый нижний углы прямоугольника, в пикселях проекта от середины клипа.
    pub window: [[f32; 2]; 2],
    /// По рядам, в ряду слева направо: место от середины кадра и насколько узелок ближе к зрителю.
    pub places: Vec<[f32; 3]>,
    /// Клетки, которых уже нет: каждая названа узелком в своём левом верхнем углу.
    pub torn: Vec<usize>,
}

impl KnotMesh {
    /// Рядов в сетке. Ноль — сетка испорчена, рисовать нечего.
    pub(crate) fn rows(&self) -> usize {
        let is_whole = self.columns > 1 && self.places.len().is_multiple_of(self.columns);
        let rows = if is_whole {
            self.places.len() / self.columns
        } else {
            0
        };
        if rows > 1 { rows } else { 0 }
    }
}

/// Гибкий клип в один момент.
#[derive(Clone, Debug, PartialEq)]
pub struct LimpLook {
    pub pieces: Vec<KnotMesh>,
    /// Сколько света и тени достаётся складкам: ноль — ровный цвет.
    pub shading: f32,
}

/// Отвечает, как картинка согнута. `None` — лежит ровно, как обычный клип.
pub trait LimpSource: Send + Sync + std::fmt::Debug {
    fn limp_at(&self, at: Moment<'_>) -> Option<LimpLook>;
}

/// Согнутые части титра. `None` — у части нет сетки: это пробел.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitBends {
    pub unit: TextUnit,
    pub meshes: Vec<Option<Arc<KnotMesh>>>,
}

impl UnitBends {
    /// Сколько частей ждёт титр: чужие позы на его буквы не ложатся.
    pub(crate) fn fits(&self, count: &TextCount) -> bool {
        self.meshes.len() == count.of(self.unit)
    }
}

impl VisualClip {
    /// Как физика согнула картинку. `None` — лежит ровно.
    pub(crate) fn limp_at(&self, at: Moment<'_>) -> Option<LimpLook> {
        self.limp.as_ref()?.limp_at(at)
    }
}
