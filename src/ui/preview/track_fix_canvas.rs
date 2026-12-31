//! Рамка отслеженного предмета, которую возвращают на место: тянут за середину или за угол.
use super::{
    canvas::{CROP_BUTTON_WIDTH, CanvasPlacement, HANDLE_SIZE, overlay_button},
    hint,
    track_canvas::Brush,
};
use crate::{
    model::{mask::MaskVector, project::ObjectOnClip, time::Time, tracking::Pose},
    state::{
        UiState,
        track_tool::{BoxGrip, BoxPart},
    },
};
use egui::{CursorIcon, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

/// Рамку нельзя сжать сильнее, чем в столько раз за одно движение.
const STRONGEST_SQUEEZE: f32 = 0.05;
const HINT: &str = "Drag the box back onto the object";

/// `shown` — предмет на экране; `None` — на этом кадре его рамке стоять негде.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    brush: &Brush<'_>,
    state: &mut UiState,
    shown: Option<&ObjectOnClip<'_>>,
    at: Time,
) {
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(
        ui,
        button,
        "Done",
        "Finish fixing the track",
        true,
        brush.config,
    )
    .clicked()
    {
        state.track_tool.stop_fixing();
        return;
    }
    let Some(shown) = shown else {
        state.track_tool.hold_box(None);
        return;
    };
    let id = ui.make_persistent_id("preview_track_fix");
    let response = ui.interact(placement.stage, id, Sense::drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Box to put back"));
    let moved = state.track_tool.moved_box(at);
    let pose = moved.unwrap_or_else(|| shown.pose_at(at));
    let corners = shown.corners_of(&pose).map(|it| brush.on_screen(it));
    if let Some(pointer) = response.hover_pos() {
        match part_under(&corners, pointer) {
            Some(BoxPart::Body) => ui.set_cursor_icon(CursorIcon::Move),
            Some(BoxPart::Corner) => ui.set_cursor_icon(CursorIcon::Crosshair),
            None => {}
        }
    }
    let (is_pressed, is_down) = ui.input(|input| {
        (
            input.pointer.primary_pressed(),
            input.pointer.primary_down(),
        )
    });
    let pointer = response.interact_pointer_pos();
    if is_pressed
        && response.is_pointer_button_down_on()
        && let Some(pointer) = pointer
    {
        let grip = part_under(&corners, pointer).map(|part| BoxGrip {
            part,
            from: brush.in_project(pointer),
            pose,
        });
        state.track_tool.hold_box(grip);
        state.return_to_tracked();
    }
    if !is_down {
        state.track_tool.hold_box(None);
    }
    if let (Some(grip), Some(pointer)) = (state.track_tool.held_box(), pointer) {
        let pose = dragged(&grip, brush.in_project(pointer));
        if pose != grip.pose {
            state.track_tool.move_box(at, pose);
        }
    }
    let pose = state.track_tool.moved_box(at).unwrap_or(pose);
    let corners = shown.corners_of(&pose).map(|it| brush.on_screen(it));
    brush.outline(&corners);
    for corner in corners {
        brush.handle(corner);
    }
    if moved.is_none() {
        hint::paint(&brush.painter, placement.stage, HINT, brush.config);
    }
}

fn dragged(grip: &BoxGrip, pointer: MaskVector) -> Pose {
    let pose = grip.pose;
    match grip.part {
        BoxPart::Body => Pose {
            place: pose.place.plus(pointer.minus(grip.from)),
            ..pose
        },
        // Середина остаётся на месте: её уже поставили на предмет.
        BoxPart::Corner => {
            let reach = |point: MaskVector| {
                let away = point.minus(pose.place);
                away.x.hypot(away.y)
            };
            let growth = reach(pointer) / reach(grip.from).max(f32::EPSILON);
            Pose {
                scale: pose.scale * growth.max(STRONGEST_SQUEEZE),
                ..pose
            }
        }
    }
}

/// Углы важнее середины: у маленькой рамки они её закрывают почти целиком.
fn part_under(corners: &[Pos2; 4], pointer: Pos2) -> Option<BoxPart> {
    let is_near =
        |corner: &Pos2| Rect::from_center_size(*corner, Vec2::splat(HANDLE_SIZE)).contains(pointer);
    if corners.iter().any(is_near) {
        return Some(BoxPart::Corner);
    }
    // Точка внутри выпуклой рамки лежит по одну сторону от всех её граней.
    let sides = [0, 1, 2, 3].map(|index| {
        let (start, end) = (corners[index], corners[(index + 1) % 4]);
        let (edge, away) = (end - start, pointer - start);
        edge.x * away.y - edge.y * away.x
    });
    let is_inside = sides.iter().all(|side| *side >= 0.0) || sides.iter().all(|side| *side <= 0.0);
    is_inside.then_some(BoxPart::Body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_taken_by_a_corner_the_middle_or_not_at_all() {
        let corners = [(0.0, 0.0), (100.0, 0.0), (100.0, 50.0), (0.0, 50.0)];
        let corners = corners.map(|(x, y)| Pos2::new(x, y));
        assert_eq!(
            part_under(&corners, Pos2::new(98.0, 3.0)),
            Some(BoxPart::Corner)
        );
        assert_eq!(
            part_under(&corners, Pos2::new(50.0, 25.0)),
            Some(BoxPart::Body)
        );
        assert_eq!(part_under(&corners, Pos2::new(50.0, 80.0)), None);
    }

    #[test]
    fn a_corner_scales_around_the_middle() {
        let pose = Pose {
            place: MaskVector::new(10.0, 10.0),
            scale: 2.0,
            rotation: 0.0,
        };
        let grip = BoxGrip {
            part: BoxPart::Corner,
            from: MaskVector::new(20.0, 10.0),
            pose,
        };
        let grown = dragged(&grip, MaskVector::new(25.0, 10.0));
        assert_eq!((grown.place, grown.scale), (pose.place, 3.0));
        assert!(dragged(&grip, pose.place).scale > 0.0);
    }
}
