//! Точка капели на кадре: куда эффект «Ripples» роняет капли, когда они падают в одно место.
use super::{
    canvas::{clip_in_sight, overlay_name},
    path_canvas::Stage,
    pick_canvas::PickStage,
};
use crate::{
    editor::{
        EditorAction,
        style_edit::{EditMoment, command_for_knob},
    },
    model::{
        creative::{DropsFall, RippleKnob, Ripples},
        ids::EffectId,
        mask::MaskVector,
    },
    state::{UiState, canvas::ProjectPoint, ripple_hold::RippleGrip},
};
use egui::{CursorIcon, PointerButton, Pos2, Rect, Sense, Ui, Vec2};
use property::KnobValue;

pub(super) fn show(ui: &mut Ui, stage: &Stage<'_>, state: &mut UiState) -> Vec<EditorAction> {
    // Во время показа точка закрывала бы картинку, а руку, которая её ведёт, бросать нельзя.
    if state.player.is_playing() && state.ripple.grip().is_none() {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let effects = stage.clip.effects().instances().iter();
    for effect in effects.filter(|effect| effect.enabled()) {
        let drips = effect
            .ripples()
            .filter(|own| own.falls() == DropsFall::Drip);
        if let Some(own) = drips {
            handle(ui, stage, state, (effect.id(), &own), &mut actions);
        }
    }
    follow_hand(ui, stage, state, &mut actions);
    actions
}

/// То же у слоя эффектов: рамки у него нет, а точка капели есть.
pub(super) fn show_on_layer(
    ui: &mut Ui,
    picking: &PickStage<'_>,
    area: Rect,
    state: &mut UiState,
) -> Vec<EditorAction> {
    let (document, at) = (picking.document, picking.at);
    let layer = document
        .sole_subject(state.selection().clips())
        .and_then(|clip| clip_in_sight(document, clip.id(), at))
        .filter(|clip| clip.is_adjustment());
    let Some(clip) = layer else {
        return Vec::new();
    };
    let sights = document.sights_of(clip.id(), document.knowledge());
    let stage = Stage {
        painter: picking.painter,
        area,
        viewport: picking.viewport,
        clip,
        sights: &sights,
        at,
        document,
        config: picking.config,
    };
    show(ui, &stage, state)
}

fn place_of(stage: &Stage<'_>, own: &Ripples<'_>) -> MaskVector {
    let [x, y] = own.place(stage.clip.local_time(stage.at));
    MaskVector::new(x, y)
}

/// Точка клипа на экране.
fn on_screen(stage: &Stage<'_>, place: MaskVector) -> Pos2 {
    let shown = stage.clip.shown_style_at(stage.at, stage.sights);
    let MaskVector { x, y } = shown.on_frame(place);
    stage.viewport.project_to_viewport(ProjectPoint { x, y })
}

/// Точка кадра под указателем.
fn under(stage: &Stage<'_>, pointer: Pos2) -> MaskVector {
    let ProjectPoint { x, y } = stage.viewport.viewport_to_project(pointer);
    MaskVector::new(x, y)
}

fn handle(
    ui: &Ui,
    stage: &Stage<'_>,
    state: &mut UiState,
    (effect, own): (EffectId, &Ripples<'_>),
    actions: &mut Vec<EditorAction>,
) {
    let place = place_of(stage, own);
    let center = on_screen(stage, place);
    if !center.is_finite() {
        return;
    }
    let look = &stage.config.layout.motion_path;
    let response = ui.interact(
        Rect::from_center_size(center, Vec2::splat(look.point_reach * 2.0)).intersect(stage.area),
        ui.make_persistent_id(("ripples-place", stage.clip.id().value(), effect.value())),
        Sense::click_and_drag(),
    );
    overlay_name(&response, "Where the drops fall");
    let is_active = response.hovered() || response.dragged();
    paint(stage, center, is_active);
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
        let shown = stage.clip.shown_style_at(stage.at, stage.sights);
        state.ripple.hold(RippleGrip {
            clip: stage.clip.id(),
            effect,
            offset: shown.on_frame(place).minus(under(stage, pressed)),
        });
        actions.push(EditorAction::BeginGesture);
    }
}

/// Точка и круг вокруг неё: так видно, что от неё расходятся волны.
fn paint(stage: &Stage<'_>, center: Pos2, is_active: bool) {
    let theme = &stage.config.theme;
    let radius = stage.config.layout.motion_path.pin_radius;
    let ink = if is_active {
        theme.accent
    } else {
        theme.overlay_text
    };
    for (width, ink) in [(3.0, theme.overlay_bg), (1.5, ink)] {
        stage
            .painter
            .circle_stroke(center, radius * 2.2, egui::Stroke::new(width, ink));
    }
    stage
        .painter
        .circle_filled(center, radius + 1.5, theme.overlay_bg);
    stage.painter.circle_filled(center, radius, ink);
}

fn follow_hand(ui: &Ui, stage: &Stage<'_>, state: &mut UiState, actions: &mut Vec<EditorAction>) {
    let Some(grip) = state
        .ripple
        .grip()
        .filter(|grip| grip.clip == stage.clip.id())
    else {
        return;
    };
    let (pointer, is_down) =
        ui.input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    if let Some(pointer) = pointer {
        let hand = under(stage, pointer).plus(grip.offset);
        let shown = stage.clip.shown_style_at(stage.at, stage.sights);
        let place = shown.untouched(hand);
        let value = KnobValue::Vector2([place.x.round(), place.y.round()]);
        let moment = EditMoment::new(stage.document, stage.at);
        let command = RippleKnob::Place
            .id()
            .and_then(|knob| command_for_knob(stage.clip, grip.effect, knob, moment, value));
        actions.push(command.map_or(EditorAction::PreviewNothing, EditorAction::Preview));
    }
    if !is_down {
        state.ripple.release();
        actions.push(EditorAction::CommitGesture);
    }
}
