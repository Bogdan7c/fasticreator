//! Линия и стрелка в кадре: тянут за концы, гнут за середину.
//!
//! Конец, который едет за предметом, тоже можно взять рукой: он останется при своём предмете, но
//! встанет к нему иначе.
use super::{
    grip_canvas,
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
    grip_canvas::paint_drawn_line(stage);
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
        let shifts = clip.held_ends_at(stage.at, stage.sights).shifts.ends;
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

/// Конец пунктира к предмету. Предмет может лежать за миллион точек от кадра, а чертят пунктир по чёрточке: дальше двух
/// диагоналей поля его всё равно не видно.
fn within_reach(from: Pos2, to: Pos2, area: egui::Rect) -> Pos2 {
    let farthest = area.size().length() * 2.0;
    let way = to - from;
    let length = way.length();
    if !length.is_finite() {
        return from;
    }
    from + way * (farthest / length.max(farthest))
}

/// Пунктир от конца к предмету, за которым он едет.
fn draw_tie(stage: &Stage<'_>, end: LineEnd, at: Pos2) {
    let Some(carry) = stage.clip.end_carry_at(end, stage.at, stage.sights) else {
        return;
    };
    let theme = &stage.config.theme;
    let object = on_screen(stage, carry.target().place);
    let path = [at, within_reach(at, object, stage.area)];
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
            if clip.tether().is_some() {
                actions.push(tied(ui, stage, (clip, *end), &shown, hand));
                return;
            }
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

/// Конец верёвки под рукой: над предметом он цепляется за него, мимо — остаётся на картинке. Alt отпускает и над
/// предметом.
fn tied(
    ui: &Ui,
    stage: &Stage<'_>,
    (clip, end): (&Clip, LineEnd),
    shown: &ClipStyle,
    hand: MaskVector,
) -> EditorAction {
    let is_free = ui.input(|input| input.modifiers.alt);
    if let Some(holder) = grip_canvas::holder_at(stage, hand).filter(|_| !is_free) {
        grip_canvas::paint_holder(stage, holder);
        let command = grip_canvas::grip(stage, clip, end, Some((holder, hand)));
        return EditorAction::Preview(command);
    }
    let place = shown.untouched(hand);
    let place = MaskVector::new(place.x.round(), place.y.round());
    let mut commands = Vec::new();
    let was_held = clip
        .physics()
        .is_some_and(|own| own.grips()[end as usize].is_some());
    if was_held {
        commands.push(grip_canvas::grip(stage, clip, end, None));
    }
    let moment = EditMoment::new(stage.document, stage.at);
    let values = [(end.knob().id(), place.into())];
    commands.extend(commands_for_shape_knobs(clip, &values, moment));
    if commands.is_empty() {
        return EditorAction::PreviewNothing;
    }
    EditorAction::Preview(EditorCommand::Group(commands))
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
    fn a_tie_to_a_lost_object_is_cut_short() {
        let area = egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(300.0, 400.0));
        let near = Pos2::new(120.0, 80.0);
        assert_eq!(within_reach(Pos2::ZERO, near, area), near);
        let far = within_reach(Pos2::ZERO, Pos2::new(3.0e9, 4.0e9), area);
        assert!((far.to_vec2().length() - 1000.0).abs() < 1.0, "{far:?}");
        let lost = Pos2::new(f32::NAN, 0.0);
        assert_eq!(within_reach(near, lost, area), near);
    }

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
