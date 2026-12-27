//! Булавки на кадре: щелчок прикалывает картинку, а потянутая булавка её гнёт.
use super::{
    canvas::{
        CROP_BUTTON_WIDTH, CanvasPlacement, ViewportTransform, clip_in_sight, overlay_button,
        overlay_name,
    },
    hint,
};
use crate::model::knowledge::KnownProject;
use crate::{
    config::AppConfig,
    editor::{
        EditorAction, EditorCommand, PinEdit, pin_edit::command_for_pin, style_edit::EditMoment,
    },
    model::{
        clip_style::ClipStyle,
        mask::MaskVector,
        pins::{MOST_PINS, PinKnob, PinNumber, PinPlace},
        project::Clip,
    },
    state::{UiState, canvas::ProjectPoint, pin_tool::PinGrip},
};
use egui::{CursorIcon, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

const EMPTY_HINT: &str = "Click the picture: pin the part that will move, then the parts that stay";
const HINT: &str = "Drag a pin to bend the picture · Click: add a pin · Delete: remove it";

/// `None` — инструмент закрыт, и кадр ничей.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &KnownProject<'_>,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    let owner = state.pin_tool.clip()?;
    // Выделили другой клип или этот удалили: гнуть больше нечего.
    let subject = document.sole_subject(state.selection().clips());
    let clip = subject.filter(|clip| clip.id() == owner && clip.pins().is_some());
    let Some(clip) = clip else {
        state.pin_tool.close();
        return None;
    };
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    let is_accent = true;
    if overlay_button(ui, button, "Done", "Finish pins", is_accent, config).clicked() {
        state.pin_tool.close();
        return Some(Vec::new());
    }
    let response = ui.interact(
        placement.stage,
        ui.make_persistent_id("preview_pins_overlay"),
        Sense::click_and_drag(),
    );
    overlay_name(&response, "Pins on the frame");
    let at = document.shown_time(state.player.playhead());
    // Курсор ушёл с клипа: картинки на экране нет, но инструмент ждёт возвращения.
    if clip_in_sight(document, clip.id(), at).is_none() {
        return Some(Vec::new());
    }
    let sights = document.sights_of(clip.id(), document.knowledge());
    let desk = Desk {
        shown: clip.shown_style_at(at, &sights),
        viewport: viewport.on_plane(clip.laid_at(at, &sights)),
        moment: EditMoment::new(document, at),
        places: clip
            .pins()
            .map(|pins| pins.places_at(clip.local_time(at)))
            .unwrap_or_default(),
        reach: config.layout.motion_path.point_reach,
        clip,
    };
    let actions = desk.follow(ui, &response, state);
    desk.paint(ui, &response, placement.stage, state, config);
    Some(actions)
}

/// Клип на кадре в этот момент и его булавки.
struct Desk<'a> {
    clip: &'a Clip,
    shown: ClipStyle,
    viewport: ViewportTransform,
    moment: EditMoment,
    places: Vec<PinPlace>,
    /// С какого расстояния булавку ещё можно взять.
    reach: f32,
}

impl Desk<'_> {
    fn screen_of(&self, place: MaskVector) -> Pos2 {
        let MaskVector { x, y } = self.shown.on_frame(place);
        self.viewport.project_to_viewport(ProjectPoint { x, y })
    }

    /// Точка кадра под указателем.
    fn on_frame(&self, pointer: Pos2) -> MaskVector {
        let ProjectPoint { x, y } = self.viewport.viewport_to_project(pointer);
        MaskVector::new(x, y)
    }

    fn pin_under(&self, pointer: Pos2) -> Option<&PinPlace> {
        let distance = |pin: &&PinPlace| self.screen_of(pin.place).distance(pointer);
        let near = self.places.iter().filter(|pin| distance(pin) <= self.reach);
        near.min_by(|one, other| distance(one).total_cmp(&distance(other)))
    }

    fn follow(&self, ui: &Ui, response: &Response, state: &mut UiState) -> Vec<EditorAction> {
        let mut actions = Vec::new();
        // Место нажатия, а не то, куда рука ушла, пока жест узнавали.
        let pressed_at = ui.input(|input| input.pointer.press_origin());
        if response.drag_started_by(PointerButton::Primary)
            && let Some(pointer) = pressed_at
            && let Some(pin) = self.pin_under(pointer)
        {
            let offset = self.shown.on_frame(pin.place).minus(self.on_frame(pointer));
            state.pin_tool.hold(PinGrip {
                pin: pin.number,
                clip: self.clip.clone(),
                offset,
            });
            actions.push(EditorAction::BeginGesture);
        }
        if let Some(grip) = state.pin_tool.grip() {
            if let Some(pointer) = response.interact_pointer_pos() {
                let hand = self.on_frame(pointer).plus(grip.offset);
                let command = self.pulled(grip, self.shown.untouched(hand));
                actions.push(command.map_or(EditorAction::PreviewNothing, EditorAction::Preview));
            }
            if response.drag_stopped() || !response.is_pointer_button_down_on() {
                state.pin_tool.release();
                actions.push(EditorAction::CommitGesture);
            }
            return actions;
        }
        if response.clicked_by(PointerButton::Primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            match self.pin_under(pointer) {
                Some(pin) => state.pin_tool.choose(Some(pin.number)),
                None => {
                    // Новую выберем, когда документ назовёт её номер: он всегда следующий.
                    let last = self.places.last().map_or(0, |pin| pin.number.value());
                    if self.places.len() < MOST_PINS {
                        state.pin_tool.choose(PinNumber::new(last + 1));
                    }
                    let place = self.shown.untouched(self.on_frame(pointer));
                    let edit = PinEdit::Add {
                        place,
                        at: self.moment.at(),
                    };
                    actions.push(EditorAction::Command(EditorCommand::EditPins {
                        clip: self.clip.id(),
                        edit,
                    }));
                }
            }
        }
        actions
    }

    /// Булавка уходит в точку клипа `place`. `None` — она там и стоит.
    fn pulled(&self, grip: &PinGrip, place: MaskVector) -> Option<EditorCommand> {
        let mut rests = grip.clip.pins()?.rests();
        let (_, rest) = rests.find(|(number, _)| *number == grip.pin)?;
        let key = PinKnob::Shift(grip.pin).id();
        let shift = place.minus(rest);
        command_for_pin(&grip.clip, key, &shift.into(), self.moment)
    }

    fn paint(
        &self,
        ui: &Ui,
        response: &Response,
        stage: Rect,
        state: &UiState,
        config: &AppConfig,
    ) {
        let painter = ui.painter().with_clip_rect(stage);
        let (theme, look) = (&config.theme, &config.layout.motion_path);
        let under_hand = response.hover_pos().and_then(|at| self.pin_under(at));
        let held = state.pin_tool.grip().map(|grip| grip.pin);
        let hovered = held.or(under_hand.map(|pin| pin.number));
        for pin in &self.places {
            let center = self.screen_of(pin.place);
            let is_chosen = state.pin_tool.chosen() == Some(pin.number);
            let is_active = is_chosen || hovered == Some(pin.number);
            let radius = look.pin_radius;
            let (fill, ring) = if is_active {
                (theme.accent, theme.overlay_text)
            } else {
                (theme.overlay_text, theme.overlay_bg)
            };
            painter.circle_filled(center, radius + 1.5, ring);
            painter.circle_filled(center, radius, fill);
            if is_chosen {
                let halo = Stroke::new(1.5, theme.accent);
                painter.circle_stroke(center, radius + 4.0, halo);
            }
            // Читалке экрана булавки названы по номерам, как в инспекторе.
            let id = ui.make_persistent_id(("pin", self.clip.id().value(), pin.number.value()));
            let place = Rect::from_center_size(center, Vec2::splat(radius));
            let name = format!("Pin {} on the picture", pin.number.value());
            overlay_name(&ui.interact(place, id, Sense::hover()), &name);
        }
        if response.hovered() {
            let icon = match (held, hovered) {
                (Some(_), _) => CursorIcon::Grabbing,
                (None, Some(_)) => CursorIcon::Grab,
                (None, None) => CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
        // Кто уже гнёт картинку, знает, как это делается: дальше подсказка только мешала бы.
        let text = match self.places.as_slice() {
            [] => EMPTY_HINT,
            pins if pins.iter().all(|pin| pin.place == pin.rest) => HINT,
            _ => return,
        };
        let taken: Vec<_> = self
            .places
            .iter()
            .map(|pin| self.screen_of(pin.place))
            .collect();
        hint::paint_beside(&painter, stage, text, &taken, config);
    }
}
