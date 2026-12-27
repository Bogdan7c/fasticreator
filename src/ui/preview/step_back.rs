//! Углы поверхности, которые ушли за край кадра, мышью не взять. Пока их ставят, картинка отходит
//! ровно настолько, чтобы все четыре были на виду.
use super::{canvas::HANDLE_SIZE, track_canvas::corners_in_hand};
use crate::model::knowledge::KnownProject;
use crate::{
    model::mask::MaskVector,
    state::{UiState, track_tool::StepBack},
};
use egui::{Ui, Vec2};

/// Дальше не отходим: на ещё меньшем кадре угол точно не поставить.
const FARTHEST: f32 = 0.3;
/// Место вокруг угла, чтобы ручка была видна целиком и её было куда тянуть.
const MARGIN: f32 = 2.0 * HANDLE_SIZE;
/// Картинка отходит плавно, но не заставляет себя ждать.
const SECONDS: f32 = 0.15;

/// Во сколько раз уменьшить кадр. `frame` — его обычный размер на экране, `stage` — место под него.
pub(super) fn share(
    ui: &Ui,
    state: &mut UiState,
    document: &KnownProject<'_>,
    frame: Vec2,
    stage: Vec2,
) -> f32 {
    let corners = corners_in_hand(state, document);
    let points = frame.x / document.settings().frame_size().width() as f32;
    // Предмета на кадре нет — и отходить не от чего.
    let needed = corners.map_or(1.0, |corners| needed(&corners.0, points, stage));
    let at = if state.player.is_playing() {
        StepBack::Playing
    } else {
        StepBack::Still(document.shown_time(state.player.playhead()))
    };
    let share = state.track_tool.step_back(at, needed);
    let id = ui.id().with("step-back");
    ui.ctx().animate_value_with_time(id, share, SECONDS)
}

/// `points` — точек экрана в пикселе проекта, пока кадр обычного размера. Углы отсчитываются от
/// середины кадра.
fn needed(corners: &[MaskVector; 4], points: f32, stage: Vec2) -> f32 {
    let room = (stage / 2.0 - Vec2::splat(MARGIN)).max(Vec2::splat(1.0));
    let fits = corners.iter().map(|corner| {
        let away = Vec2::new(corner.x.abs(), corner.y.abs()) * points;
        (room.x / away.x.max(1.0)).min(room.y / away.y.max(1.0))
    });
    fits.fold(1.0, f32::min).max(FARTHEST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_steps_back_just_enough() {
        let stage = Vec2::new(1000.0, 500.0);
        let at = |x: f32, y: f32| {
            let near = MaskVector::new(10.0, 10.0);
            needed(&[near, MaskVector::new(x, y), near, near], 0.5, stage)
        };
        // Угол на виду, даже если он за краем самого кадра.
        assert_eq!(at(400.0, 300.0), 1.0);
        let share = at(0.0, -900.0);
        assert!((900.0 * 0.5 * share - (250.0 - MARGIN)).abs() < 0.1);
        assert_eq!(at(1e6, 0.0), FARTHEST);
    }
}
