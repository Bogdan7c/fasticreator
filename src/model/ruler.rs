//! Единственное место, где модель спрашивает у движка размер нарисованного.
//!
//! Буквы меряет тот же набор, что рисует кадр, а он живёт в движке. Клип, который стоит за соседом,
//! обязан знать размер соседа в любой момент, и передавать его отовсюду, где спрашивают место клипа,
//! было бы негде.
use super::{
    project::{Clip, ClipSights, LaidArea, Project},
    time::Time,
};

/// Рамка титра или фигуры в точках самого клипа. `None` — у клипа другого вида размера здесь не узнать,
/// или букв в титре нет.
pub fn drawn_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    crate::engine::drawn_area(clip, at, sights)
}

/// Рамка графики: вокруг её деталей, какими их показывает эта копия.
pub fn graphic_area(document: &Project, clip: &Clip, at: Time) -> Option<LaidArea> {
    crate::engine::untouched_area(document, clip, at)
}
