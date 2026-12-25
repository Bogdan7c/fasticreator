//! Единственное место, где модель спрашивает у движка размер нарисованного.
//!
//! Буквы меряет тот же набор, что рисует кадр, а он живёт в движке. Клип, который стоит за соседом,
//! обязан знать размер соседа в любой момент, и передавать его отовсюду, где спрашивают место клипа,
//! было бы негде.
use super::{
    ids::ClipId,
    project::{Clip, ClipSights, LaidArea, Project},
    settings::FrameSize,
    time::Time,
};

/// Рамка титра или фигуры в точках самого клипа. `None` — у клипа другого вида размера здесь не узнать,
/// или букв в титре нет.
pub fn drawn_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    crate::engine::drawn_area(clip, at, sights)
}

/// Прямоугольник вокруг всего, что видно у клипов `clips`, в кадре открытого монтажа.
pub fn area_on_frame(document: &Project, clips: &[ClipId], at: Time) -> Option<LaidArea> {
    crate::engine::area_on_frame(document, clips, at)
}

/// То, что видно внутри составного клипа, в кадре открытого монтажа. `None` — это другой клип или пустой.
pub fn content_on_frame(document: &Project, clip: &Clip, at: Time) -> Option<LaidArea> {
    crate::engine::content_on_frame(document, clip, at)
}

/// Ширина самого длинного слова титра в точках кадра. `None` — это не титр или букв в нём нет.
pub fn widest_word(clip: &Clip, at: Time, frame: FrameSize) -> Option<f32> {
    crate::engine::widest_word(clip, at, frame)
}

/// Ширина написанного в титре, если его ничто не теснит, в точках кадра. `None` — букв нет.
pub fn words_width(clip: &Clip, frame: FrameSize) -> Option<f32> {
    let area = crate::engine::letters_area(clip, clip.start(), frame)?;
    Some(area.size.x)
}

/// Во сколько раз ужмутся слова `text` на месте титра `clip`. Единица — помещаются как есть.
pub fn squeeze_of(text: &str, clip: &Clip, frame: FrameSize) -> f32 {
    crate::engine::squeeze_of(text, clip, frame)
}

/// Рамка графики: вокруг её деталей, какими их показывает эта копия.
pub fn graphic_area(document: &Project, clip: &Clip, at: Time) -> Option<LaidArea> {
    crate::engine::untouched_area(document, clip, at)
}
