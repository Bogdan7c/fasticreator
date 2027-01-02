//! Углы плоской поверхности предмета. Трекер знает, как она поворачивалась, но не знает, под каким
//! углом она стояла сначала: это показывает человек, ставя углы на картинку.
use super::{
    canvas::{CROP_BUTTON_WIDTH, CanvasPlacement, HANDLE_SIZE, overlay_button},
    hint,
    track_canvas::Brush,
};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        ids::ObjectId,
        mask::MaskVector,
        project::{ObjectOnClip, TrackingEdit},
        time::Time,
        tracking::{Corners, FitEdit, SurfaceFit, projected},
    },
    state::{
        UiState,
        surface_search::SurfacePhase,
        track_tool::{SurfaceGrip, SurfacePart},
    },
};
use egui::{CursorIcon, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use projection::{Projection, Quad};

const HINT: &str = "Drag the corners onto the flat surface";
const PICK_HINT: &str = "Click another surface or drag the corners";
const BUTTON_GAP: f32 = 6.0;
/// На сколько клеток делит поверхность сетка: по ней видно, верно ли угадан наклон.
const GRID: usize = 4;
/// На поверхности с такой короткой стороной, в точках экрана, сетка закрыла бы всю картинку.
const SMALLEST_FOR_GRID: f32 = 60.0;

/// Предмет, чью поверхность показывают, на экране.
pub(super) struct ShownSurface<'a> {
    pub(super) object: ObjectId,
    /// Углы, которые уже ставили.
    pub(super) fit: &'a SurfaceFit,
    pub(super) shown: &'a ObjectOnClip<'a>,
    pub(super) at: Time,
}

impl ShownSurface<'_> {
    fn corners(&self) -> Option<Corners> {
        let fitted = self.fit.at(self.shown.frame_from(self.at));
        self.shown.surface_at(self.at, fitted)
    }

    /// Ставит углы на показанном кадре. На других кадрах, где их ставили, они остаются.
    fn put(&self, corners: Corners) -> EditorAction {
        let at = self.shown.frame_from(self.at);
        self.edit(FitEdit::Put { at, corners })
    }

    /// Убирает поправку показанного кадра, а если она одна или стоит на другом кадре — все.
    fn reset(&self) -> FitEdit {
        let at = self.shown.frame_from(self.at);
        if self.fit.keys().len() > 1 && self.fit.key_at(at).is_some() {
            FitEdit::Remove { at }
        } else {
            FitEdit::Clear
        }
    }

    fn edit(&self, edit: FitEdit) -> EditorAction {
        let object = self.object;
        let edit = TrackingEdit::Surface { object, edit };
        EditorAction::Command(EditorCommand::EditTracking(edit))
    }
}

/// `surface` — `None`, если на этом кадре предмета не видно.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    brush: &Brush<'_>,
    state: &mut UiState,
    surface: Option<&ShownSurface<'_>>,
) -> Vec<EditorAction> {
    let mut actions = Vec::new();
    let controls = placement.controls;
    let done = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(
        ui,
        done,
        "Done",
        "Finish fitting corners",
        true,
        brush.config,
    )
    .clicked()
    {
        release(state, &mut actions);
        state.track_tool.stop_fitting();
        return actions;
    }
    let Some(surface) = surface else {
        release(state, &mut actions);
        return actions;
    };
    let reset = done.translate(Vec2::new(-(CROP_BUTTON_WIDTH + BUTTON_GAP), 0.0));
    if !surface.fit.is_empty() {
        let edit = surface.reset();
        let (label, name) = match edit {
            FitEdit::Remove { .. } => ("Remove fix", "Remove the corners of this frame"),
            _ => ("Reset", "Reset corners"),
        };
        let reset = overlay_button(ui, reset, label, name, false, brush.config);
        if reset.leads_to(&["tracking.edit_surface"]).clicked() {
            actions.push(surface.edit(edit));
            return actions;
        }
    }
    if let Some(corners) = surface.corners() {
        state.track_tool.surfaces.stand_on(corners);
    }
    let resized = resize_buttons(ui, reset, brush, state);
    if let Some(corners) = resized
        && let Some(first) = surface.shown.surface_from_frame(surface.at, corners)
    {
        actions.push(surface.put(first));
        return actions;
    }
    let id = ui.make_persistent_id("preview_surface_corners");
    let response = ui.interact(placement.stage, id, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Corners of the surface"));
    let Some(corners) = surface.corners() else {
        return actions;
    };
    let on_screen = corners.0.map(|corner| brush.on_screen(corner));
    if let Some(pointer) = response.hover_pos() {
        match part_under(&on_screen, pointer) {
            Some(SurfacePart::Corner(_)) => ui.set_cursor_icon(CursorIcon::Crosshair),
            Some(SurfacePart::Whole) => ui.set_cursor_icon(CursorIcon::Move),
            None => {}
        }
    }
    let (is_pressed, is_down) = ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.primary_pressed(), pointer.primary_down())
    });
    let pointer = response.interact_pointer_pos();
    if response.clicked()
        && let Some(pointer) = pointer
        && part_under(&on_screen, pointer).is_none()
        && state.track_tool.surfaces.phase != SurfacePhase::Off
    {
        // Щелчок мимо нынешних углов: они встанут на поверхность под рукой.
        state.track_tool.surfaces.pick(brush.in_project(pointer));
    }
    if is_pressed
        && response.is_pointer_button_down_on()
        && let Some(pointer) = pointer
        && let Some(part) = part_under(&on_screen, pointer)
    {
        actions.push(EditorAction::BeginGesture);
        state.track_tool.hold_surface(Some(SurfaceGrip {
            part,
            from: brush.in_project(pointer),
            corners,
        }));
        state.return_to_tracked();
    }
    let mut seen = corners;
    if let (Some(grip), Some(pointer)) = (state.track_tool.held_surface(), pointer) {
        let moved = dragged(&grip, brush.in_project(pointer));
        // Через вогнутые и перекрученные углы рука проходит: поверхность ждёт на последнем верном.
        if moved != corners
            && let Some(first) = surface.shown.surface_from_frame(surface.at, moved)
        {
            actions.push(surface.put(first));
            seen = moved;
        }
    }
    if !is_down {
        release(state, &mut actions);
    }
    paint(brush, seen);
    if let Some(hint) = hint_for(state, surface) {
        hint::paint(&brush.painter, placement.stage, &hint, brush.config);
    }
    actions
}

/// `None` — углы стоят, и говорить не о чем.
fn hint_for(state: &UiState, surface: &ShownSurface<'_>) -> Option<String> {
    let is_fitted = !surface.fit.is_empty();
    let count = surface.fit.keys().len();
    if count > 1 {
        return Some(format!(
            "Corners are set on {count} frames and blend in between"
        ));
    }
    match state.track_tool.surfaces.phase {
        SurfacePhase::Looking { share } if !is_fitted => Some(format!(
            "{HINT} · Finding the surface… {:.0}%",
            share * 100.0
        )),
        SurfacePhase::Ready if !is_fitted => Some(PICK_HINT.to_owned()),
        _ => (!is_fitted).then(|| HINT.to_owned()),
    }
}

/// Кнопки «крупнее» и «мельче» рядом с «Reset»: они видны, когда под точкой нашлось несколько
/// поверхностей. Отдаёт углы новой.
fn resize_buttons(
    ui: &mut Ui,
    reset: Rect,
    brush: &Brush<'_>,
    state: &mut UiState,
) -> Option<Corners> {
    let surfaces = &mut state.track_tool.surfaces;
    if !surfaces.can_resize(1) && !surfaces.can_resize(-1) {
        return None;
    }
    let mut place = reset;
    let mut is_changed = false;
    for (label, name, by) in [
        ("Larger", "Fit a larger surface", 1),
        ("Smaller", "Fit a smaller surface", -1),
    ] {
        place = place.translate(Vec2::new(-(CROP_BUTTON_WIDTH + BUTTON_GAP), 0.0));
        let resize = overlay_button(ui, place, label, name, false, brush.config);
        let is_pressed = resize.leads_to(&["tracking.edit_surface"]).clicked();
        if is_pressed && surfaces.can_resize(by) {
            surfaces.resize(by);
            is_changed = true;
        }
    }
    surfaces
        .current()
        .filter(|_| is_changed)
        .map(|surface| surface.on_frame)
}

/// Одно движение руки — одна запись истории.
pub(super) fn release(state: &mut UiState, actions: &mut Vec<EditorAction>) {
    if state.track_tool.held_surface().is_some() {
        state.track_tool.hold_surface(None);
        actions.push(EditorAction::CommitGesture);
    }
}

fn dragged(grip: &SurfaceGrip, pointer: MaskVector) -> Corners {
    let moved = pointer.minus(grip.from);
    match grip.part {
        SurfacePart::Whole => grip.corners.map(|corner| corner.plus(moved)),
        SurfacePart::Corner(taken) => {
            let mut corners = grip.corners;
            corners.0[taken] = corners.0[taken].plus(moved);
            corners
        }
    }
}

/// Какую часть поверхности берут. Ближний угол важнее середины.
fn part_under(corners: &[Pos2; 4], pointer: Pos2) -> Option<SurfacePart> {
    let is_near = |index: &usize| {
        Rect::from_center_size(corners[*index], Vec2::splat(HANDLE_SIZE)).contains(pointer)
    };
    if let Some(corner) = (0..corners.len()).find(is_near) {
        return Some(SurfacePart::Corner(corner));
    }
    // Углы идут по часовой стрелке: точка внутри лежит справа от каждой стороны.
    let is_inside = (0..corners.len()).all(|index| {
        let (start, end) = (corners[index], corners[(index + 1) % corners.len()]);
        let (edge, away) = (end - start, pointer - start);
        edge.x * away.y - edge.y * away.x >= 0.0
    });
    is_inside.then_some(SurfacePart::Whole)
}

fn paint(brush: &Brush<'_>, corners: Corners) {
    let on_screen = corners.0.map(|corner| brush.on_screen(corner));
    let sides = (0..on_screen.len()).map(|index| {
        let next = on_screen[(index + 1) % on_screen.len()];
        on_screen[index].distance(next)
    });
    let is_roomy = sides.fold(f32::INFINITY, f32::min) >= SMALLEST_FOR_GRID;
    let square = Quad::upright([0.5, 0.5], [1.0, 1.0]);
    let lying = Projection::between(&square, &corners.into());
    if let Some(lying) = lying.filter(|_| is_roomy) {
        for line in 1..GRID {
            let share = line as f32 / GRID as f32;
            let ends = [
                [MaskVector::new(share, 0.0), MaskVector::new(share, 1.0)],
                [MaskVector::new(0.0, share), MaskVector::new(1.0, share)],
            ];
            for [from, to] in ends {
                if let (Some(from), Some(to)) = (projected(&lying, from), projected(&lying, to)) {
                    brush.faint(brush.on_screen(from), brush.on_screen(to));
                }
            }
        }
    }
    brush.outline(&on_screen);
    for corner in on_screen {
        brush.handle(corner);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_surface_is_taken_by_its_corner_or_whole() {
        let corners = [(0.0, 0.0), (100.0, 10.0), (90.0, 60.0), (5.0, 80.0)];
        let on_screen = corners.map(|(x, y)| Pos2::new(x, y));
        let under = |x, y| part_under(&on_screen, Pos2::new(x, y));
        assert_eq!(under(97.0, 12.0), Some(SurfacePart::Corner(1)));
        assert_eq!(under(50.0, 40.0), Some(SurfacePart::Whole));
        assert_eq!(under(98.0, 60.0), None);

        let corners = Corners(corners.map(|(x, y)| MaskVector::new(x, y)));
        let from = MaskVector::new(5.0, 5.0);
        let to = MaskVector::new(8.0, 1.0);
        let grip = |part| SurfaceGrip {
            part,
            from,
            corners,
        };
        let one = dragged(&grip(SurfacePart::Corner(2)), to);
        assert_eq!(one.0[2], MaskVector::new(93.0, 56.0));
        assert_eq!(one.0[1], corners.0[1]);
        let whole = dragged(&grip(SurfacePart::Whole), to);
        assert_eq!(whole.0[0], MaskVector::new(3.0, -4.0));
    }
}
