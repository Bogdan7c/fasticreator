//! Связи на кадре: конец линии цепляют за предмет, отпустив его над ним, а шарнир показывает, что под ним.
use super::{
    met_canvas::{self, Meeting},
    path_canvas::Stage,
    physics_canvas::corners_of,
};
use crate::{
    editor::{EditorCommand, PhysicsEdit},
    model::{mask::MaskVector, physics::JointKind, project::Clip, shape::LineEnd},
    state::canvas::ProjectPoint,
    widgets::physics_art,
};
use egui::{Pos2, Shape, Stroke};

/// Размер значка шарнира на экране.
const JOINT: f32 = 7.0;
const MOTOR: f32 = 20.0;

fn on_screen(stage: &Stage<'_>, MaskVector { x, y }: MaskVector) -> Pos2 {
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Углы кадра, чуть внутри него: картинка точно по кадру — тоже фон.
fn frame_corners(stage: &Stage<'_>) -> impl Iterator<Item = Pos2> {
    const INSIDE: f32 = 0.49;
    let frame = stage.document.settings().frame_size();
    let half = MaskVector::new(
        frame.width() as f32 * INSIDE,
        frame.height() as f32 * INSIDE,
    );
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    corners
        .map(|(x, y)| on_screen(stage, MaskVector::new(half.x * x, half.y * y)))
        .into_iter()
}

/// Верхний предмет под точкой кадра, за который можно держаться. Фон во весь кадр не считается: на него попадает
/// любой бросок.
pub(super) fn holder_at<'a>(stage: &Stage<'a>, place: MaskVector) -> Option<&'a Clip> {
    let pointer = on_screen(stage, place);
    let holders = stage.document.holders_beside(stage.clip.id()).into_iter();
    let mut shown = holders.filter(|holder| holder.timeline().contains(stage.at));
    shown.find(|holder| {
        let Some(corners) = corners_of(stage, holder) else {
            return false;
        };
        let ring = [corners];
        let is_backdrop = holder.physics().is_none()
            && frame_corners(stage).all(|corner| met_canvas::is_inside(&ring, corner));
        !is_backdrop && met_canvas::is_inside(&ring, pointer)
    })
}

/// Правка, после которой конец линии держится за `holder` в точке кадра, а без него — отпущен.
pub(super) fn grip(
    stage: &Stage<'_>,
    clip: &Clip,
    end: LineEnd,
    held: Option<(&Clip, MaskVector)>,
) -> EditorCommand {
    EditorCommand::EditPhysics {
        clip: clip.id(),
        edit: PhysicsEdit::Grip {
            end,
            held: held.map(|(holder, place)| (holder.id(), place)),
            seen_at: stage.at,
        },
    }
}

/// Обводит предмет, за который зацепится конец под рукой.
pub(super) fn paint_holder(stage: &Stage<'_>, holder: &Clip) {
    if let Some(corners) = corners_of(stage, holder) {
        met_canvas::paint(stage, &corners, Meeting::Touches);
    }
}

/// Верёвка такой, какой её нарисовали: сама она к этому моменту уже висит иначе.
pub(super) fn paint_drawn_line(stage: &Stage<'_>) {
    const DASH: f32 = 4.0;
    let Some(shape) = stage.clip.shape() else {
        return;
    };
    let shifts = stage.clip.held_ends_at(stage.at, stage.sights).shifts;
    if shifts.course.is_none() {
        return;
    }
    let drawn = crate::model::shape::EndShifts {
        course: None,
        ..shifts
    };
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let course = shape.course_at(stage.clip.local_time(stage.at), &drawn);
    let points: Vec<Pos2> = course
        .into_iter()
        .map(|place| on_screen(stage, shown.on_frame(place)))
        .collect();
    let theme = &stage.config.theme;
    for (width, ink) in [(2.5, theme.overlay_bg), (1.0, theme.overlay_text)] {
        let stroke = Stroke::new(width, ink.gamma_multiply(0.5));
        stage
            .painter
            .extend(Shape::dashed_line(&points, stroke, DASH, DASH));
    }
}

/// Шарнир: точка, предметы, которые он держит, и стрелка у мотора.
pub(super) fn paint_joint(stage: &Stage<'_>, joint: JointKind) {
    let place = stage.clip.shown_style_at(stage.at, stage.sights).middle();
    let named = stage.clip.physics().map(|own| own.grips().clone());
    let named: Vec<_> = named
        .iter()
        .flatten()
        .flatten()
        .flat_map(|grip| grip.pieces.clone())
        .collect();
    let bodies = stage.document.bodies_beside(stage.clip.id());
    let pointer = on_screen(stage, place);
    for body in bodies {
        let Some(corners) = corners_of(stage, body) else {
            continue;
        };
        let is_held = if named.is_empty() {
            met_canvas::is_inside(std::slice::from_ref(&corners), pointer)
        } else {
            named.contains(&body.id())
        };
        if is_held && body.timeline().contains(stage.at) {
            met_canvas::paint(stage, &corners, Meeting::Touches);
        }
    }
    let theme = &stage.config.theme;
    stage
        .painter
        .circle_filled(pointer, JOINT + 1.5, theme.overlay_bg);
    stage
        .painter
        .circle_stroke(pointer, JOINT, Stroke::new(2.0, theme.accent));
    stage.painter.circle_filled(pointer, 2.0, theme.accent);
    if joint == JointKind::Motor {
        physics_art::turning(stage.painter, pointer, MOTOR, theme.accent);
    }
}
