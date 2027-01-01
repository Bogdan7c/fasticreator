//! Рамка фигуры на экране: своя или по размеру текста, который она облегает.
use super::letters::letters_box;
use crate::model::{
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    project::{Clip, ClipSights, FittedFrames, LaidArea, Project, WrappedTitle},
    settings::FrameSize,
    shape::ShapeKind,
    time::Time,
};

/// Во столько раз овал шире прямоугольника, который в него вписан.
const AROUND_CORNERS: f32 = std::f32::consts::SQRT_2;

/// Рамка фигуры от середины клипа. `None` — клип показывает не фигуру.
pub fn shape_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    let own = clip.shape_area(at, sights)?;
    Some(fitted_area(clip, at, sights).unwrap_or(own))
}

/// Рамка по тексту вместе с отступами. `None` — фигура ничего не облегает или букв в титрах нет.
pub fn fitted_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    let text = text_area(clip, at, sights)?;
    let padding = clip.padding_at(at);
    Some(LaidArea {
        center: text.center,
        size: text.size.plus(padding.times(2.0)),
    })
}

/// Место, которое облегает фигура, без отступов: буквы от верха заглавных до опорной линии, в точках
/// фигуры.
pub fn text_area(clip: &Clip, at: Time, sights: &ClipSights) -> Option<LaidArea> {
    let kind = clip.shape()?.kind();
    let titles = clip.wrapped_at(at, sights);
    let frame = sights.frame();
    let corners = titles
        .iter()
        .flat_map(|title| corners_on_plate(title, frame));
    let text = LaidArea::around(corners)?;
    let roundness = match kind {
        ShapeKind::Ellipse => AROUND_CORNERS,
        _ => 1.0,
    };
    Some(LaidArea {
        size: text.size.times(roundness),
        ..text
    })
}

fn corners_on_plate(title: &WrappedTitle<'_>, frame: FrameSize) -> Vec<MaskVector> {
    let corners = letters_corners(title.clip, title.moment, frame).into_iter();
    corners.map(|corner| title.on_plate(corner)).collect()
}

/// Углы того, что у титра написано, в его собственных точках.
pub(crate) fn letters_corners(title: &Clip, at: Time, frame: FrameSize) -> Vec<MaskVector> {
    let letters = letters_box(title, at, frame);
    letters.into_iter().flat_map(LaidArea::corners).collect()
}

/// Рамки фигуры сейчас и после того, как ей велят облегать `titles`.
pub fn frames_when_wrapped(
    document: &Project,
    plate: ClipId,
    titles: &[ClipId],
    at: Time,
    knowledge: &Knowledge,
) -> Option<FittedFrames> {
    let area_in = |document: &Project| {
        let clip = document.clip(plate)?;
        shape_area(clip, at, &document.sights_of(plate, knowledge))
    };
    let before = area_in(document)?;
    let same = FittedFrames {
        before,
        after: before,
    };
    // Примеряем на копии: рамка видна только вместе с привязкой титров.
    let mut tried = document.clone();
    match tried.wrap_titles(plate, titles, same, at, knowledge) {
        Ok(_) => Some(FittedFrames {
            before,
            after: area_in(&tried)?,
        }),
        // Такие титры не подходят: причину назовёт сама правка.
        Err(_) => Some(same),
    }
}

#[cfg(test)]
#[path = "fit_tests.rs"]
mod tests;
