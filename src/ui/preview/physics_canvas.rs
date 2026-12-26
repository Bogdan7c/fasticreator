//! Физика на кадре: стрелка и круг силы, обводка тех, с кем предмет столкнётся, и путь, который он пролетел.
//!
//! Обведено всё, обо что предмет стукнется, а то, что он пролетит насквозь, приглушено: молча никто сквозь никого не
//! проходит. Во время показа линий нет: они закрывали бы картинку.
use super::{
    canvas::overlay_name,
    grip_canvas,
    met_canvas::{self, Meeting},
    particles_canvas::DASH,
    path_canvas::Stage,
};
use crate::{
    editor::{
        EditorAction, EditorCommand, PhysicsEdit, physics_edit::command_for_physics,
        style_edit::EditMoment,
    },
    engine::visible_area,
    model::{
        mask::MaskVector,
        physics::{ForceKind, MeetingRule, Physics, PhysicsKnob, PhysicsRole},
        project::{Clip, PHYSICS_STEPS},
        time::{TICKS_PER_SECOND, Time},
    },
    state::{
        UiState,
        canvas::ProjectPoint,
        physics_desk::{ForceGrip, ForceHold},
    },
};
use egui::{Color32, CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use property::KnobValue;

/// Длина стрелки у силы в сто процентов, доля высоты кадра.
const ARROW_LENGTH: f32 = 0.2;
const ARROW_HEAD: f32 = 10.0;
const CIRCLE_STEPS: u16 = 72;
/// Через столько шагов расчёта стоят точки пути.
const DOT_EVERY: i64 = 4;
const DOT: f32 = 1.5;
/// Больше точек на экране уже сливаются в кашу.
const MOST_DOTS: i64 = 300;
/// Ближе этого точки одного тела не ставят.
const DOTS_APART: f32 = 11.0;
/// Титр из сотни букв закрасил бы точками весь кадр.
const MOST_PIECES: usize = 24;
/// Насколько бледнее обведено то, что пролетают насквозь.
const FAINT: f32 = 0.45;

/// Имя, под которым окно помнит, чьих соседей сейчас показывают щелчком.
pub(crate) fn picking_id() -> egui::Id {
    egui::Id::new("physics-picks-for")
}

pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let is_held = state.physics.grip().is_some();
    let Some(physics) = stage.clip.physics() else {
        return Vec::new();
    };
    if state.player.is_playing() && !is_held {
        return Vec::new();
    }
    let mut actions = Vec::new();
    if let Some(force) = physics.force() {
        paint_force(stage, physics, force);
        handle(ui, stage, state, (physics, force), &mut actions);
        follow_hand(ui, stage, state, &mut actions);
        return actions;
    }
    if let Some(joint) = stage.clip.joint() {
        grip_canvas::paint_joint(stage, joint);
        return actions;
    }
    // Верёвка держит других, а своего пути у неё нет.
    if physics.role().falls() {
        paint_way(stage);
    }
    let picks = ui.data(|kept| kept.get_temp(picking_id())) == Some(stage.clip.id().value())
        && physics.meeting_rule() != MeetingRule::Everything;
    let silhouettes = &state.particles.silhouettes;
    if met_canvas::is_cut_out(stage.clip) {
        for ring in met_canvas::rings_of(stage, silhouettes, stage.clip) {
            met_canvas::paint(stage, &ring, Meeting::Touches);
        }
    }
    if picks {
        // Промах мимо предмета не выделяет другой клип: выбирают соседей, а не то, что править.
        let id = ui.make_persistent_id("physics-pick-miss");
        ui.interact(stage.area, id, Sense::click());
    }
    // Дорожки идут сверху вниз, а щелчок достаётся тому, кого показали последним.
    for other in stage.document.bodies_beside(stage.clip.id()).iter().rev() {
        if !other.timeline().contains(stage.at) {
            continue;
        }
        let corners = || Vec::from_iter(corners_of(stage, other));
        let rings = if met_canvas::is_cut_out(other) {
            met_canvas::rings_of(stage, silhouettes, other)
        } else {
            corners()
        };
        let meeting = if agree(stage.clip, other) && agree(other, stage.clip) {
            Meeting::Touches
        } else {
            Meeting::PassesThrough
        };
        for ring in &rings {
            met_canvas::paint(stage, ring, meeting);
        }
        if picks {
            // Пока человека вырезают, края нет, и щёлкают по всей картинке.
            let place = if rings.is_empty() { corners() } else { rings };
            actions.extend(pick(ui, stage, other, &place));
        }
    }
    actions
}

/// Согласен ли клип сталкиваться с другим, если спросить только его.
fn agree(clip: &Clip, other: &Clip) -> bool {
    let Some(physics) = clip.physics() else {
        return true;
    };
    let is_named = physics.named().contains(&other.id());
    match physics.meeting_rule() {
        MeetingRule::Everything => true,
        MeetingRule::Only => is_named,
        MeetingRule::Except => !is_named,
    }
}

fn on_screen(stage: &Stage<'_>, MaskVector { x, y }: MaskVector) -> Pos2 {
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Углы рамки вокруг точек.
fn around(places: &[Pos2]) -> Option<Vec<Pos2>> {
    let around = Rect::from_points(places);
    let corners = [
        around.left_top(),
        around.right_top(),
        around.right_bottom(),
        around.left_bottom(),
    ];
    around.is_positive().then(|| corners.to_vec())
}

/// Край предмета там, где он сейчас лежит.
pub(super) fn corners_of(stage: &Stage<'_>, clip: &Clip) -> Option<Vec<Pos2>> {
    let area = visible_area(stage.document, clip, stage.at)?;
    let sights = stage.document.sights_of(clip.id());
    let shown = clip.shown_style_at(stage.at, &sights);
    if let Some(mut borders) = clip.limp_borders(stage.at, &sights) {
        let screen = |border: Vec<MaskVector>| -> Vec<Pos2> {
            border
                .into_iter()
                .map(|place| on_screen(stage, place))
                .collect()
        };
        if borders.len() == 1 {
            return borders.pop().map(screen);
        }
        let all: Vec<Pos2> = borders.into_iter().flat_map(screen).collect();
        return around(&all);
    }
    if let Some(pieces) = clip.fallen_pieces_at(stage.at, &sights) {
        // Распавшийся титр обведён одной рамкой вокруг всех букв.
        let size = clip
            .text_presentation()?
            .style_at(clip.local_time(stage.at));
        let reach = size.format.size * shown.scale_y() / 100.0 / 2.0;
        let edge = MaskVector::new(reach, reach);
        let places = pieces.into_iter().flatten().flat_map(|ride| {
            [ride.place.minus(edge), ride.place.plus(edge)].map(|place| on_screen(stage, place))
        });
        return around(&places.collect::<Vec<_>>());
    }
    let ride = clip.ride_of_fall(stage.at, &sights);
    let corners = area.corners().into_iter().map(|corner| {
        let place = shown.on_frame(corner);
        on_screen(stage, ride.map_or(place, |ride| ride.carried(place)))
    });
    Some(corners.collect())
}

/// Щелчок по предмету называет его в «Collides with» или вычёркивает.
fn pick(ui: &Ui, stage: &Stage<'_>, other: &Clip, rings: &[Vec<Pos2>]) -> Option<EditorAction> {
    let place = Rect::from_points(&rings.concat()).intersect(stage.area);
    let id = ui.make_persistent_id(("physics-pick", other.id().value()));
    let pointer = ui.input(|input| input.pointer.latest_pos());
    // Рядом с человеком лежит чужое: щелчок мимо его края — не по нему.
    let sense = match pointer {
        Some(pointer) if met_canvas::is_inside(rings, pointer) => Sense::click(),
        _ => Sense::hover(),
    };
    let response = ui.interact(place, id, sense);
    overlay_name(&response, &format!("Collides: {}", other.title()));
    if response.hovered() && sense.senses_click() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.clicked().then(|| {
        EditorAction::Command(EditorCommand::EditPhysics {
            clip: stage.clip.id(),
            edit: PhysicsEdit::ToggleName(other.id()),
        })
    })
}

/// Путь предмета от отпускания до курсора и дальше, сколько уже посчитано.
fn paint_way(stage: &Stage<'_>) {
    let Some(released) = stage.clip.released_at() else {
        return;
    };
    let end = stage.clip.end().ticks();
    let step = TICKS_PER_SECOND / PHYSICS_STEPS;
    let whole = (end - released.ticks()).max(0) / step;
    let every = DOT_EVERY.max(whole / MOST_DOTS);
    let mut last: Vec<Option<Pos2>> = Vec::new();
    // Приколотая ткань никуда не летит: точки её середины легли бы клубком.
    let role = stage.clip.physics().map(Physics::role);
    let whole = if role == Some(PhysicsRole::Cloth) {
        0
    } else {
        whole
    };
    let theme = &stage.config.theme;
    let shade = theme.overlay_bg.gamma_multiply(FAINT);
    for number in 1..=whole / every {
        let at = Time::from_ticks(released.ticks() + number * every * step);
        let places = places_at(stage, at);
        last.resize(places.len(), None);
        for (dot, last) in places.into_iter().zip(&mut last).take(MOST_PIECES) {
            // Лежащее тело точек не копит, а летящее ставит их не чаще, чем видит глаз.
            if last.is_some_and(|last| last.distance(dot) < DOTS_APART) {
                continue;
            }
            *last = Some(dot);
            stage.painter.circle_filled(dot, DOT + 1.0, shade);
            stage.painter.circle_filled(dot, DOT, theme.overlay_text);
        }
    }
    if stage.clip.falls_apart() || stage.at <= released {
        return;
    }
    if let Some(corners) = corners_of(stage, stage.clip) {
        let mut points = corners;
        points.extend(points.first().copied());
        for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.accent)] {
            stage.painter.line(points.clone(), Stroke::new(width, ink));
        }
    }
}

/// Где в этот момент середины тел клипа.
fn places_at(stage: &Stage<'_>, at: Time) -> Vec<Pos2> {
    if let Some(borders) = stage.clip.limp_borders(at, stage.sights) {
        let middles = borders.into_iter().filter(|border| !border.is_empty());
        let middles = middles.map(|border| {
            let sum = border.iter().copied().reduce(MaskVector::plus);
            sum.unwrap_or(MaskVector::ZERO)
                .times(1.0 / border.len() as f32)
        });
        return middles.map(|place| on_screen(stage, place)).collect();
    }
    if let Some(pieces) = stage.clip.fallen_pieces_at(at, stage.sights) {
        let rides = pieces.into_iter().flatten();
        return rides.map(|ride| on_screen(stage, ride.place)).collect();
    }
    let ride = stage.clip.ride_of_fall(at, stage.sights);
    ride.map(|ride| on_screen(stage, ride.place))
        .into_iter()
        .collect()
}

fn number(stage: &Stage<'_>, physics: &Physics, knob: PhysicsKnob) -> f32 {
    physics.number_at(knob, stage.clip.local_time(stage.at))
}

/// Середина силы и её ручка, в точках кадра.
fn force_ends(stage: &Stage<'_>, physics: &Physics, force: ForceKind) -> [MaskVector; 2] {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let middle = shown.middle();
    let (length, degrees) = if force.is_everywhere() {
        let share = number(stage, physics, PhysicsKnob::Strength) / 100.0;
        (
            share * arrow_unit(stage),
            number(stage, physics, PhysicsKnob::Direction) + shown.rotation,
        )
    } else {
        let reach = number(stage, physics, PhysicsKnob::Reach);
        (reach * shown.scale_y() / 100.0, 0.0)
    };
    let way = MaskVector::new(length, 0.0).turned(degrees);
    [middle, middle.plus(way)]
}

/// Длина стрелки в сто процентов, в точках кадра.
fn arrow_unit(stage: &Stage<'_>) -> f32 {
    stage.document.settings().frame_size().height() as f32 * ARROW_LENGTH
}

fn paint_force(stage: &Stage<'_>, physics: &Physics, force: ForceKind) {
    let ends = force_ends(stage, physics, force);
    let theme = &stage.config.theme;
    let [middle, tip] = ends.map(|place| on_screen(stage, place));
    if force.is_everywhere() {
        arrow(stage, middle, tip, theme.accent);
        return;
    }
    let radius = ends[1].minus(ends[0]).length();
    let points: Vec<Pos2> = (0..=CIRCLE_STEPS)
        .map(|step| {
            let turn = f32::from(step) / f32::from(CIRCLE_STEPS) * 360.0;
            let way = MaskVector::new(radius, 0.0).turned(turn);
            on_screen(stage, ends[0].plus(way))
        })
        .collect();
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.accent)] {
        let stroke = Stroke::new(width, ink);
        let line = Shape::dashed_line(&points, stroke, DASH, DASH);
        stage.painter.extend(line);
    }
}

fn arrow(stage: &Stage<'_>, tail: Pos2, tip: Pos2, ink: Color32) {
    let way = tip - tail;
    if way.length() < 1.0 {
        return;
    }
    let along = way.normalized();
    let wing = |side: f32| tip - along * ARROW_HEAD + along.rot90() * ARROW_HEAD * 0.6 * side;
    let shade = stage.config.theme.overlay_bg;
    for (width, ink) in [(4.0, shade), (2.0, ink)] {
        let stroke = Stroke::new(width, ink);
        for ends in [[tail, tip], [wing(1.0), tip], [wing(-1.0), tip]] {
            stage.painter.line_segment(ends, stroke);
        }
    }
}

fn handle(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    (physics, force): (&Physics, ForceKind),
    actions: &mut Vec<EditorAction>,
) {
    let [_, place] = force_ends(stage, physics, force);
    let center = on_screen(stage, place);
    if !center.is_finite() {
        return;
    }
    let (hold, name) = if force.is_everywhere() {
        (ForceHold::Tip, format!("{} arrow", force.label()))
    } else {
        (ForceHold::Edge, format!("{} edge", force.label()))
    };
    let look = &stage.config.layout.motion_path;
    let reach = Rect::from_center_size(center, Vec2::splat(look.point_reach * 2.0));
    let response = ui.interact(
        reach.intersect(stage.area),
        ui.make_persistent_id(("force", stage.clip.id().value(), &name)),
        Sense::click_and_drag(),
    );
    overlay_name(&response, &name);
    let is_active = response.hovered() || response.dragged();
    let theme = &stage.config.theme;
    let ink = if is_active {
        theme.accent
    } else {
        theme.overlay_text
    };
    let painter = stage.painter;
    painter.circle_filled(center, look.pin_radius + 1.5, theme.overlay_bg);
    painter.circle_filled(center, look.pin_radius, ink);
    if is_active {
        ui.ctx().set_cursor_icon(if response.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    if response.drag_started_by(PointerButton::Primary)
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        state.physics.hold(ForceGrip {
            clip: stage.clip.clone(),
            hold,
            offset: place.minus(under(stage, pressed)),
        });
        actions.push(EditorAction::BeginGesture);
    }
}

/// Точка кадра под указателем.
fn under(stage: &Stage<'_>, pointer: Pos2) -> MaskVector {
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    MaskVector::new(x, y)
}

fn follow_hand(ui: &Ui, stage: &Stage<'_>, state: &mut UiState, actions: &mut Vec<EditorAction>) {
    let Some(grip) = state.physics.grip() else {
        return;
    };
    if grip.clip.id() != stage.clip.id() {
        return;
    }
    let (pointer, is_down) =
        ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    if let Some(pointer) = pointer {
        let hand = under(stage, pointer).plus(grip.offset);
        let command = led(stage, grip, hand);
        actions.push(command.map_or(EditorAction::PreviewNothing, EditorAction::Preview));
    }
    if !is_down {
        state.physics.release();
        actions.push(EditorAction::CommitGesture);
    }
}

/// Правка, после которой ручка силы стоит в точке кадра `hand`. `None` — она там и стоит.
fn led(stage: &Stage<'_>, grip: &ForceGrip, hand: MaskVector) -> Option<EditorCommand> {
    let clip = &grip.clip;
    let shown = clip.shown_style_at(stage.at, stage.sights);
    let way = hand.minus(shown.middle());
    if !way.is_finite() {
        return None;
    }
    let changes = match grip.hold {
        ForceHold::Tip => {
            let strength = (way.length() / arrow_unit(stage) * 100.0).round();
            let mut changes = vec![(PhysicsKnob::Strength, strength)];
            // У силы, которой нет, нет и направления.
            if strength > 0.0 {
                let degrees = way.y.atan2(way.x).to_degrees() - shown.rotation;
                changes.push((PhysicsKnob::Direction, degrees.round()));
            }
            changes
        }
        ForceHold::Edge => {
            let grown = (shown.scale_y() / 100.0).max(0.01);
            vec![(PhysicsKnob::Reach, (way.length() / grown).round())]
        }
    };
    let moment = EditMoment::new(stage.document, stage.at);
    let commands = changes.into_iter().filter_map(|(knob, value)| {
        command_for_physics(clip, knob.id(), &KnobValue::Number(value), moment)
    });
    let mut commands: Vec<_> = commands.collect();
    match commands.len() {
        0 | 1 => commands.pop(),
        _ => Some(EditorCommand::Group(commands)),
    }
}
