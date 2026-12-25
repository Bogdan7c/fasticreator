//! Линия и стрелка в кадре: тянут за концы, гнут за середину.
//!
//! Конец, который едет за предметом, тоже можно взять рукой: он останется при своём предмете, но
//! встанет к нему иначе.
use super::{
    path_canvas::Stage,
    shape_canvas::{Spot, show_handle, snap_point},
};
use crate::{
    editor::{
        EditorAction, EditorCommand, shape_edit::commands_for_shape_knobs, style_edit::EditMoment,
    },
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        project::Clip,
        shape::{LineEnd, Shape, ShapeKnob},
    },
    state::{
        UiState,
        canvas::{ProjectPoint, ShapeGrip, ShapeHold},
    },
};
use egui::{Pos2, Shape as Drawing, Stroke, Ui};
use std::f32::consts::FRAC_PI_4;

/// Короче этого на экране линию уже не гнут: ручки лежали бы друг на друге.
const ROOM_FOR_BEND: f32 = 36.0;
/// Ближе этого к прямой, в точках экрана, изгиб пропадает: иначе линию было бы не выпрямить.
const STRAIGHT_REACH: f32 = 5.0;
const TIE_DASH: f32 = 4.0;

pub(super) fn show(
    ui: &mut Ui,
    stage: &Stage<'_>,
    shape: &Shape,
    state: &mut UiState,
) -> Vec<EditorAction> {
    let line = Line::of(stage.clip, shape, stage);
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let screen = |place: MaskVector| on_screen(stage, shown.on_frame(place));
    let [start, finish] = line.ends.map(screen);
    for (end, at) in LineEnd::BOTH.into_iter().zip([start, finish]) {
        draw_tie(stage, end, at);
    }
    let mut actions = Vec::new();
    let mut handles = vec![
        (start, ShapeHold::End(LineEnd::Start)),
        (finish, ShapeHold::End(LineEnd::Finish)),
    ];
    if start.distance(finish) >= ROOM_FOR_BEND {
        handles.insert(0, (screen(line.middle()), ShapeHold::Bend));
    }
    for (at, hold) in handles {
        if show_handle(ui, stage, Spot::exact(at), hold, state, &mut actions) {
            drag(ui, stage, state, &mut actions);
        }
    }
    actions
}

/// Линия в точках клипа, концы — там, куда их увели предметы.
struct Line {
    ends: [MaskVector; 2],
    bend: MaskVector,
}

impl Line {
    fn of(clip: &Clip, shape: &Shape, stage: &Stage<'_>) -> Self {
        let local = clip.local_time(stage.at);
        let shifts = clip.held_ends_at(stage.at, stage.sights).shifts.0;
        let bend = shape.value_at(ShapeKnob::Bend.id(), local);
        Self {
            ends: LineEnd::BOTH.map(|end| shape.end_at(end, local).plus(shifts[end as usize])),
            bend: match bend.as_ref().and_then(property::KnobValue::vector) {
                Some(&[x, y]) => MaskVector::new(x, y),
                _ => MaskVector::ZERO,
            },
        }
    }

    fn straight_middle(&self) -> MaskVector {
        self.ends[0].plus(self.ends[1]).times(0.5)
    }

    fn middle(&self) -> MaskVector {
        self.straight_middle().plus(self.bend)
    }
}

/// Пунктир от конца к предмету, за которым он едет.
fn draw_tie(stage: &Stage<'_>, end: LineEnd, at: Pos2) {
    let Some(carry) = stage.clip.end_carry_at(end, stage.at, stage.sights) else {
        return;
    };
    let theme = &stage.config.theme;
    let object = on_screen(stage, carry.target().place);
    let path = [at, object];
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.accent)] {
        let dashes = Drawing::dashed_line(&path, Stroke::new(width, ink), TIE_DASH, TIE_DASH);
        stage.painter.extend(dashes);
    }
    stage.painter.circle_filled(object, 3.0, theme.accent);
}

fn drag(ui: &Ui, stage: &Stage<'_>, state: &UiState, actions: &mut Vec<EditorAction>) {
    let Some(ShapeGrip { clip, hold, offset }) = state.canvas.shape_grip() else {
        return;
    };
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let (Some(pointer), Some(shape)) = (pointer, clip.shape()) else {
        return;
    };
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    let hand = MaskVector::new(x, y).plus(*offset);
    let line = Line::of(clip, shape, stage);
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let (knob, place) = match hold {
        ShapeHold::End(end) => {
            let other = line.ends[1 - *end as usize];
            let hand = if ui.input(|input| input.modifiers.shift) {
                even_turn(shown.on_frame(other), hand)
            } else {
                hand.plus(snap_point(ui, stage, state, hand, [true, true]))
            };
            let place = clip.end_for_shown(*end, hand, stage.at, stage.sights);
            (end.knob(), place)
        }
        ShapeHold::Bend => (ShapeKnob::Bend, bend_to(stage, &shown, &line, hand)),
        _ => return,
    };
    let place = MaskVector::new(place.x.round(), place.y.round());
    let values = [(knob.id(), place.into())];
    let commands =
        commands_for_shape_knobs(clip, &values, EditMoment::new(stage.document, stage.at));
    actions.push(match commands.len() {
        0 => EditorAction::PreviewNothing,
        _ => EditorAction::Preview(EditorCommand::Group(commands)),
    });
}

/// Изгиб, при котором середина линии окажется под рукой.
fn bend_to(stage: &Stage<'_>, shown: &ClipStyle, line: &Line, hand: MaskVector) -> MaskVector {
    let straight = line.straight_middle();
    let on_frame = shown.on_frame(straight);
    if on_screen(stage, on_frame).distance(on_screen(stage, hand)) < STRAIGHT_REACH {
        return MaskVector::ZERO;
    }
    shown.untouched(hand).minus(straight)
}

/// Место руки, повёрнутое вокруг `from` к ближайшему из углов через 45°.
pub(super) fn even_turn(from: MaskVector, hand: MaskVector) -> MaskVector {
    let reach = hand.minus(from);
    let angle = (reach.y.atan2(reach.x) / FRAC_PI_4).round() * FRAC_PI_4;
    let way = MaskVector::new(angle.cos(), angle.sin());
    // Длина — проекция руки: линия не убегает от неё дальше, чем сама рука.
    from.plus(way.times(reach.x * way.x + reach.y * way.y))
}

pub(super) fn on_screen(stage: &Stage<'_>, place: MaskVector) -> Pos2 {
    let (x, y) = (place.x, place.y);
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_turns_the_line_by_even_steps() {
        let from = MaskVector::new(10.0, 10.0);
        let turned = |x, y| even_turn(from, MaskVector::new(x, y));
        assert_eq!(turned(110.0, 14.0), MaskVector::new(110.0, 10.0));
        let slanted = turned(110.0, 100.0);
        assert!((slanted.x - slanted.y).abs() < 0.01, "{slanted:?}");
        let up = turned(12.0, -90.0);
        assert!((up.x - 10.0).abs() < 0.01 && (up.y + 90.0).abs() < 0.01);
    }
}
