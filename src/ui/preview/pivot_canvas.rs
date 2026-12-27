//! Точка, вокруг которой клип растёт и вертится, прямо на кадре.
//!
//! Пока она в середине, её не видно: отметка закрывала бы буквы титра, а двигать её нужно не
//! каждому. Показывает её инспектор или она сама, когда стоит не в середине.
use super::{canvas::overlay_name, path_canvas::Stage};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{clip_style::ClipStyle, mask::MaskVector, pivot::PivotSpot},
    state::{
        UiState,
        canvas::{PathGrip, PathHold, ProjectPoint},
    },
};
use egui::{CursorIcon, PointerButton, Pos2, Rect, Sense, Stroke, Ui, Vec2};

pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let clip = stage.clip;
    let is_moved = !is_centered(stage);
    let is_wanted = is_moved || state.canvas.shows_pivot_of(clip.id());
    if !is_wanted || state.player.is_playing() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let center = screen_of(stage, shown.pivot_place());
    let look = &stage.config.layout.motion_path;
    let place = Rect::from_center_size(center, Vec2::splat(look.point_reach * 2.0));
    let id = ui.make_persistent_id(("clip-pivot", clip.id().value()));
    let response = ui.interact(place, id, Sense::drag());
    overlay_name(&response, "Pivot on the picture");
    draw(stage, center, response.hovered() || response.dragged());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Grab);
    }
    if response.drag_started_by(PointerButton::Primary) {
        state.canvas.hold_path(PathGrip {
            clip: clip.id(),
            hold: PathHold::Pivot,
            offset: MaskVector::ZERO,
        });
        actions.push(EditorAction::BeginGesture);
    }
    let grip = state.canvas.path_grip();
    let is_held = grip.is_some_and(|grip| grip.clip == clip.id() && grip.hold == PathHold::Pivot);
    if !is_held {
        return actions;
    }
    if let Some(pointer) = response
        .interact_pointer_pos()
        .filter(|_| response.dragged())
    {
        let is_free = ui.input(|input| input.modifiers.alt);
        let snapped = (!is_free)
            .then(|| snapped(stage, &shown, pointer))
            .flatten();
        let pivot = snapped.unwrap_or_else(|| {
            let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
            shown.untouched(MaskVector::new(x, y))
        });
        if pivot != clip.style().pivot {
            actions.push(stage.command(EditorCommand::SetClipPivot {
                clip: clip.id(),
                pivot,
                seen_at: stage.at,
            }));
        }
    }
    if response.drag_stopped() {
        state.canvas.release_path();
        actions.push(EditorAction::CommitGesture);
    }
    actions
}

/// Стоит ли точка в середине клипа: знак там не говорит ничего нового и мешал бы брать сам клип.
fn is_centered(stage: &Stage<'_>) -> bool {
    /// Ближе этого расстояния, в пикселях проекта, точки стоят в одном месте.
    const SAME_PLACE: f32 = 0.01;
    let pivot = stage.clip.style().pivot;
    let is_near = |center: MaskVector| pivot.minus(center).length() < SAME_PLACE;
    let resting = || {
        crate::engine::resting_area(
            stage.document,
            stage.clip,
            stage.at,
            stage.document.knowledge(),
        )
    };
    is_near(MaskVector::ZERO) || resting().is_some_and(|area| is_near(area.center))
}

/// Угол, сторона или середина того, что у клипа видно, если рука рядом.
fn snapped(stage: &Stage<'_>, shown: &ClipStyle, pointer: Pos2) -> Option<MaskVector> {
    let area = crate::engine::resting_area(
        stage.document,
        stage.clip,
        stage.at,
        stage.document.knowledge(),
    )?;
    let reach = stage.config.layout.motion_path.point_reach;
    let distance = |spot: &MaskVector| screen_of(stage, shown.on_frame(*spot)).distance(pointer);
    let spots = PivotSpot::ALL.map(|spot| spot.within(&area));
    let nearest = spots
        .into_iter()
        .min_by(|left, right| distance(left).total_cmp(&distance(right)))?;
    (distance(&nearest) <= reach).then_some(nearest)
}

fn screen_of(stage: &Stage<'_>, place: MaskVector) -> Pos2 {
    stage.viewport.project_to_viewport(ProjectPoint {
        x: place.x,
        y: place.y,
    })
}

/// Кружок с крестом: светлый на тёмной подложке, чтобы он читался на любом кадре.
fn draw(stage: &Stage<'_>, center: Pos2, is_active: bool) {
    let theme = &stage.config.theme;
    let radius = stage.config.layout.motion_path.pivot_radius;
    let color = if is_active {
        theme.accent
    } else {
        theme.overlay_text
    };
    for (stroke, color) in [(3.0, theme.overlay_bg), (1.5, color)] {
        let stroke = Stroke::new(stroke, color);
        stage.painter.circle_stroke(center, radius, stroke);
        for arm in [Vec2::X, Vec2::Y] {
            let arm = arm * (radius + 3.0);
            stage
                .painter
                .line_segment([center - arm, center + arm], stroke);
        }
    }
}
