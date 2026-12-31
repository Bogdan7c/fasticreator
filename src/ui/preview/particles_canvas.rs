//! Частицы на кадре: откуда они летят, куда дует ветер и где стоят силы.
//!
//! Источник и силу ведут за середину, размер меняют за край. Ветер — стрелка: её остриё показывает, куда и как
//! сильно он дует. Все эти числа стоят и в инспекторе, и ключи на них обычные.
use super::{canvas::overlay_name, met_canvas, path_canvas::Stage};
use crate::{
    editor::{
        EditorAction, EditorCommand, particles_edit::command_for_particles, style_edit::EditMoment,
    },
    model::{
        mask::MaskVector,
        project::Clip,
        simulation::{Force, ForceKnob, ForcePush, ParticleKnob, ParticleOrigin, Simulation},
        time::Time,
    },
    state::{
        UiState,
        canvas::ProjectPoint,
        last_choice::LastChoice,
        particle_desk::{ParticleGrip, ParticleHold},
    },
};
use egui::{CursorIcon, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use property::{Id, KnobValue};

/// Во сколько прямых рисуется круг: на глаз он уже гладкий.
const CIRCLE_STEPS: u16 = 72;
pub(super) const DASH: f32 = 5.0;
/// Где в кадре стоит стрелка ветра, в долях его сторон от середины: там её не закрывает то, что снимают.
const WIND_PLACE: [f32; 2] = [0.3, -0.32];
/// Столько секунд ветра показывает длина стрелки.
const WIND_SECONDS: f32 = 0.5;
/// Крылья острия в пикселях экрана.
const ARROW_HEAD: f32 = 10.0;

pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    let clip = stage.clip;
    let Some(simulation) = clip.simulation() else {
        return Vec::new();
    };
    let is_held = state.particles.grip().is_some();
    // Во время показа линии закрывали бы картинку, а руку, которая ведёт силу под запись, бросать нельзя.
    if state.player.is_playing() && !is_held {
        return Vec::new();
    }
    met_canvas::show(stage, &state.particles.silhouettes);
    let mut actions = Vec::new();
    let view = View::of(simulation, clip.local_time(stage.at), stage);
    let open = state.particles.open_of(clip);
    view.paint_source(stage);
    view.paint_wind(stage);
    for force in &view.forces {
        if Some(force.number) == open {
            paint_force(stage, force);
            state.see(LastChoice::Force {
                clip: clip.id(),
                force: force.number,
            });
        }
    }
    let mut holds = Vec::new();
    if view
        .source
        .is_some_and(|source| source.origin != ParticleOrigin::Point)
    {
        holds.push(ParticleHold::SourceEdge);
    }
    holds.push(ParticleHold::Wind);
    holds.extend(open.map(ParticleHold::ForceEdge));
    // Середины стоят поверх краёв: за них берутся чаще всего.
    holds.extend(view.source.map(|_| ParticleHold::Source));
    holds.extend(
        view.forces
            .iter()
            .map(|force| ParticleHold::Force(force.number)),
    );
    for hold in holds {
        handle(ui, stage, state, (&view, hold), &mut actions);
    }
    follow_hand(ui, stage, state, &mut actions);
    actions
}

/// Источник в один момент, в точках клипа.
#[derive(Clone, Copy)]
struct Source {
    origin: ParticleOrigin,
    place: MaskVector,
    /// Половины сторон.
    reach: MaskVector,
    turn: f32,
}

impl Source {
    /// Точка источника, повёрнутого вместе со своей серединой.
    fn point(&self, x: f32, y: f32) -> MaskVector {
        let (sin, cos) = self.turn.to_radians().sin_cos();
        let way = MaskVector::new(self.reach.x * x, self.reach.y * y);
        let turned = MaskVector::new(way.x * cos - way.y * sin, way.x * sin + way.y * cos);
        self.place.plus(turned)
    }
}

/// Всё, что рисуется поверх кадра.
struct View {
    /// `None` — частицы летят с чужого клипа: двигать надо его.
    source: Option<Source>,
    /// Хвост и остриё ветра.
    wind: [MaskVector; 2],
    forces: Vec<Force>,
}

impl View {
    fn of(simulation: &Simulation, at: Time, stage: &Stage<'_>) -> Self {
        let number = |knob| simulation.number_at(knob, at);
        let origin = simulation.origin_at(at);
        let source = (!origin.needs_clip()).then(|| Source {
            origin,
            place: simulation.vector_at(ParticleKnob::Place, at),
            reach: match origin {
                ParticleOrigin::Point => MaskVector::ZERO,
                ParticleOrigin::Line => {
                    let sides = simulation.vector_at(ParticleKnob::Sides, at);
                    MaskVector::new(sides.x / 2.0, 0.0)
                }
                _ => simulation.vector_at(ParticleKnob::Sides, at).times(0.5),
            },
            turn: number(ParticleKnob::Turn),
        });
        let tail = wind_tail(stage);
        let (sin, cos) = number(ParticleKnob::WindTurn).to_radians().sin_cos();
        let length = number(ParticleKnob::Wind) * WIND_SECONDS;
        Self {
            source,
            wind: [tail, tail.plus(MaskVector::new(cos * length, sin * length))],
            forces: simulation.forces_at(at),
        }
    }

    fn force(&self, hold: ParticleHold) -> Option<&Force> {
        let (ParticleHold::Force(number) | ParticleHold::ForceEdge(number)) = hold else {
            return None;
        };
        self.forces.iter().find(|force| force.number == number)
    }

    /// Где стоит ручка, в точках клипа. Большой источник уходит за кадр, поэтому из нескольких мест берётся
    /// первое, которое видно.
    fn place_of(&self, hold: ParticleHold, stage: &Stage<'_>) -> Option<MaskVector> {
        let seen = |places: &[MaskVector]| {
            let is_seen = |place: &&MaskVector| stage.area.contains(on_screen(stage, **place));
            places.iter().find(is_seen).or(places.first()).copied()
        };
        match hold {
            ParticleHold::Source => {
                let source = self.source.as_ref()?;
                Some(within_frame(stage, source.place))
            }
            ParticleHold::SourceEdge => {
                let source = self.source.as_ref()?;
                let ways: &[(f32, f32)] = match source.origin {
                    ParticleOrigin::Line => &[(1.0, 0.0), (-1.0, 0.0)],
                    _ => &[(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)],
                };
                let places: Vec<_> = ways.iter().map(|(x, y)| source.point(*x, *y)).collect();
                // Источник шире кадра: ручка края стоит на его границе, а не за ней.
                seen(&places).map(|place| within_frame(stage, place))
            }
            ParticleHold::Wind => Some(self.wind[1]),
            ParticleHold::Force(_) => Some(self.force(hold)?.place),
            ParticleHold::ForceEdge(_) => {
                let force = self.force(hold)?;
                let way = |degrees: f32| {
                    let (sin, cos) = degrees.to_radians().sin_cos();
                    let way = MaskVector::new(cos, sin).times(force.radius);
                    force.place.plus(way)
                };
                if force.push == ForcePush::Blow {
                    return Some(way(force.turn_degrees));
                }
                seen(&[0.0, 180.0, -90.0, 90.0].map(way))
            }
        }
    }

    fn paint_source(&self, stage: &Stage<'_>) {
        let Some(source) = &self.source else {
            return;
        };
        let outline: Vec<Pos2> = match source.origin {
            ParticleOrigin::Line => vec![source.point(-1.0, 0.0), source.point(1.0, 0.0)],
            ParticleOrigin::Box => [
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ]
            .map(|(x, y)| source.point(x, y))
            .into(),
            ParticleOrigin::Ellipse => circle(|x, y| source.point(x, y)),
            _ => return,
        }
        .into_iter()
        .map(|place| on_screen(stage, place))
        .collect();
        dashed(stage, &outline);
    }

    fn paint_wind(&self, stage: &Stage<'_>) {
        let [tail, tip] = self.wind.map(|place| on_screen(stage, place));
        let theme = &stage.config.theme;
        let way = tip - tail;
        let text = egui::FontId::proportional(12.0);
        let beside = tail + Vec2::new(0.0, -14.0);
        for (away, ink) in [(1.0, theme.overlay_bg), (0.0, theme.overlay_text)] {
            stage.painter.text(
                beside + Vec2::splat(away),
                egui::Align2::CENTER_BOTTOM,
                "Wind",
                text.clone(),
                ink,
            );
        }
        if way.length() < 1.0 {
            return;
        }
        let along = way.normalized();
        let wing = |side: f32| tip - along * ARROW_HEAD + along.rot90() * ARROW_HEAD * 0.6 * side;
        for (width, ink) in [(4.0, theme.overlay_bg), (2.0, theme.accent)] {
            let stroke = Stroke::new(width, ink);
            stage.painter.line_segment([tail, tip], stroke);
            stage.painter.line_segment([wing(1.0), tip], stroke);
            stage.painter.line_segment([wing(-1.0), tip], stroke);
        }
    }
}

fn circle(point: impl Fn(f32, f32) -> MaskVector) -> Vec<MaskVector> {
    (0..=CIRCLE_STEPS)
        .map(|step| {
            let turn = f32::from(step) / f32::from(CIRCLE_STEPS) * std::f32::consts::TAU;
            point(turn.cos(), turn.sin())
        })
        .collect()
}

/// Точка клипа на экране.
fn on_screen(stage: &Stage<'_>, place: MaskVector) -> Pos2 {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let MaskVector { x, y } = shown.on_frame(place);
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Та же точка клипа, если она в кадре, а если нет — ближайшая на его краю: снег идёт из-за верхнего края, и
/// взяться за его источник иначе не выйдет.
fn within_frame(stage: &Stage<'_>, place: MaskVector) -> MaskVector {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let frame = stage.document.settings().frame_size();
    let half = MaskVector::new(frame.width() as f32, frame.height() as f32).times(0.5);
    let on_frame = shown.on_frame(place);
    if !on_frame.is_finite() {
        return place;
    }
    let inside = MaskVector::new(
        on_frame.x.clamp(-half.x, half.x),
        on_frame.y.clamp(-half.y, half.y),
    );
    if inside == on_frame {
        place
    } else {
        shown.untouched(inside)
    }
}

/// Хвост стрелки ветра, в точках клипа: в кадре он стоит на месте, куда бы ни уехал клип.
fn wind_tail(stage: &Stage<'_>) -> MaskVector {
    let frame = stage.document.settings().frame_size();
    let [x, y] = WIND_PLACE;
    let place = MaskVector::new(frame.width() as f32 * x, frame.height() as f32 * y);
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let own = shown.untouched(place);
    if own.is_finite() { own } else { place }
}

fn paint_force(stage: &Stage<'_>, force: &Force) {
    let around = circle(|x, y| {
        let way = MaskVector::new(x, y).times(force.radius);
        force.place.plus(way)
    });
    let around: Vec<Pos2> = around
        .into_iter()
        .map(|place| on_screen(stage, place))
        .collect();
    dashed(stage, &around);
    if force.push == ForcePush::Blow {
        let (sin, cos) = force.turn_degrees.to_radians().sin_cos();
        let tip = force
            .place
            .plus(MaskVector::new(cos, sin).times(force.radius));
        let ends = [force.place, tip].map(|place| on_screen(stage, place));
        let ink = stage.config.theme.overlay_text;
        stage.painter.line_segment(ends, Stroke::new(1.5, ink));
    }
}

fn dashed(stage: &Stage<'_>, points: &[Pos2]) {
    let theme = &stage.config.theme;
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, theme.overlay_text)] {
        let stroke = Stroke::new(width, ink);
        stage
            .painter
            .extend(Shape::dashed_line(points, stroke, DASH, DASH));
    }
}

fn name_of(hold: ParticleHold, simulation: &Simulation) -> String {
    match hold {
        ParticleHold::Source => "Source of the particles".to_owned(),
        ParticleHold::SourceEdge => "Source edge".to_owned(),
        ParticleHold::Wind => "Wind".to_owned(),
        ParticleHold::Force(force) => {
            format!("{} on the picture", simulation.force_name(force))
        }
        ParticleHold::ForceEdge(force) => format!("{} edge", simulation.force_name(force)),
    }
}

fn handle(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    (view, hold): (&View, ParticleHold),
    actions: &mut Vec<EditorAction>,
) {
    let (Some(place), Some(simulation)) = (view.place_of(hold, stage), stage.clip.simulation())
    else {
        return;
    };
    let center = on_screen(stage, place);
    if !center.is_finite() {
        return;
    }
    let look = &stage.config.layout.motion_path;
    let name = name_of(hold, simulation);
    let response = ui.interact(
        Rect::from_center_size(center, Vec2::splat(look.point_reach * 2.0)).intersect(stage.area),
        ui.make_persistent_id(("particles", stage.clip.id().value(), &name)),
        Sense::click_and_drag(),
    );
    overlay_name(&response, &name);
    let is_active = response.hovered() || response.dragged();
    paint_handle(stage, center, hold, is_active);
    if is_active {
        ui.ctx().set_cursor_icon(if response.dragged() {
            CursorIcon::Grabbing
        } else {
            CursorIcon::Grab
        });
    }
    if let (true, ParticleHold::Force(force)) = (response.clicked(), hold) {
        state.choose_force(stage.clip.id(), force);
    }
    if response.drag_started_by(PointerButton::Primary)
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        let shown = stage.clip.shown_style_at(stage.at, stage.sights);
        state.hold_particles(ParticleGrip {
            clip: stage.clip.clone(),
            hold,
            offset: shown.on_frame(place).minus(under(stage, pressed)),
        });
        actions.push(EditorAction::BeginGesture);
    }
}

/// Точка кадра под указателем.
fn under(stage: &Stage<'_>, pointer: Pos2) -> MaskVector {
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    MaskVector::new(x, y)
}

fn paint_handle(stage: &Stage<'_>, center: Pos2, hold: ParticleHold, is_active: bool) {
    let theme = &stage.config.theme;
    let radius = stage.config.layout.motion_path.pin_radius;
    let radius = match hold {
        ParticleHold::Source | ParticleHold::Force(_) => radius,
        ParticleHold::SourceEdge | ParticleHold::Wind | ParticleHold::ForceEdge(_) => radius - 1.0,
    };
    let ink = if is_active {
        theme.accent
    } else {
        theme.overlay_text
    };
    stage
        .painter
        .circle_filled(center, radius + 1.5, theme.overlay_bg);
    stage.painter.circle_filled(center, radius, ink);
}

fn follow_hand(ui: &Ui, stage: &Stage<'_>, state: &mut UiState, actions: &mut Vec<EditorAction>) {
    let Some(grip) = state.particles.grip() else {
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
        state.particles.release();
        actions.push(EditorAction::CommitGesture);
    }
}

fn pixels(place: MaskVector) -> KnobValue {
    KnobValue::Vector2([place.x.round(), place.y.round()])
}

/// Длина и направление пути, градусами.
fn course(way: MaskVector) -> [f32; 2] {
    [
        way.length().round(),
        way.y.atan2(way.x).to_degrees().round(),
    ]
}

/// Правка, после которой ручка стоит в точке кадра `hand`. `None` — она там и стоит.
fn led(stage: &Stage<'_>, grip: &ParticleGrip, hand: MaskVector) -> Option<EditorCommand> {
    let clip: &Clip = &grip.clip;
    let simulation = clip.simulation()?;
    let view = View::of(simulation, clip.local_time(stage.at), stage);
    let place = clip.shown_style_at(stage.at, stage.sights).untouched(hand);
    if !place.is_finite() {
        return None;
    }
    let changes: Vec<(Id, KnobValue)> = match grip.hold {
        ParticleHold::Source => {
            let source = view.source?;
            // Ручка источника за кадром стоит на границе: ведут её, а едет он на столько же.
            let from = view.place_of(grip.hold, stage)?;
            let moved = source.place.plus(place.minus(from));
            vec![(ParticleKnob::Place.id(), pixels(moved))]
        }
        ParticleHold::SourceEdge => {
            let source = view.source?;
            let way = place.minus(source.place);
            let (sin, cos) = (-source.turn).to_radians().sin_cos();
            let own = MaskVector::new(way.x * cos - way.y * sin, way.x * sin + way.y * cos);
            let sides = simulation.vector_at(ParticleKnob::Sides, clip.local_time(stage.at));
            let down = if source.origin == ParticleOrigin::Line {
                sides.y
            } else {
                own.y.abs() * 2.0
            };
            let sides = MaskVector::new(own.x.abs() * 2.0, down);
            vec![(ParticleKnob::Sides.id(), pixels(sides))]
        }
        ParticleHold::Wind => {
            let [length, degrees] = course(place.minus(view.wind[0]));
            let mut changes = vec![(
                ParticleKnob::Wind.id(),
                KnobValue::Number((length / WIND_SECONDS).round()),
            )];
            // У ветра, которого нет, нет и направления.
            if length > 0.0 {
                let degrees = KnobValue::Number(degrees);
                changes.push((ParticleKnob::WindTurn.id(), degrees));
            }
            changes
        }
        ParticleHold::Force(force) => vec![(ForceKnob::Place.id(force), pixels(place))],
        ParticleHold::ForceEdge(number) => {
            let force = view.force(grip.hold)?;
            let [length, degrees] = course(place.minus(force.place));
            let mut changes = vec![(
                ForceKnob::Radius.id(number),
                KnobValue::Number(length.max(1.0)),
            )];
            if force.push == ForcePush::Blow {
                let degrees = KnobValue::Number(degrees);
                changes.push((ForceKnob::Turn.id(number), degrees));
            }
            changes
        }
    };
    let moment = EditMoment::new(stage.document, stage.at);
    let mut commands: Vec<_> = changes
        .iter()
        .filter_map(|(key, value)| command_for_particles(clip, *key, value, moment))
        .collect();
    match commands.len() {
        0 | 1 => commands.pop(),
        _ => Some(EditorCommand::Group(commands)),
    }
}
