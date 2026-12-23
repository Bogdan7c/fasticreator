//! Рука на кадре: взялся за цвет и повёл — вверх светлее, вбок насыщеннее.
//!
//! Какие ручки при этом двигаются, решает открытый в панели инструмент; здесь только указатель,
//! кружок и подсказка.
use super::canvas::{
    CROP_BUTTON_WIDTH, CanvasPlacement, ViewportTransform, clip_in_sight, overlay_button,
};
use crate::{
    config::AppConfig,
    editor::{
        EditorAction,
        color_grip::{ColorGrip, NoGrip, Pull, Pulled, Reading, Sideways},
    },
    model::project::Project,
    state::{
        UiState,
        color_hand::{ColorHand, Picked},
    },
    ui::{
        inspector::{OpenCorrection, with_open_correction},
        scopes::plate,
    },
    workspace::scopes::ScopeKind,
};
use egui::{CursorIcon, Pos2, Rect, Response, Sense, Stroke, Ui, WidgetInfo, WidgetType};

/// Первые точки пути не считаются: рука дрожит, а ведя вверх, чуть уходит вбок.
const SLACK: f32 = 8.0;
const RING: f32 = 9.0;
const RING_WIDTH: f32 = 2.0;
const OUT_OF_SIGHT: &str = "Move the playhead over the clip";
const COLORLESS: &str = "No color here: this tool needs one";
const MISSING_KNOBS: &str = "Update this correction to edit it on the picture";
const HUE_HINT: &str = "Shift  ↔ hue";

/// Ведёт правку. `None` — рука убрана, просмотр свободен.
pub(super) fn show(
    ui: &mut Ui,
    placement: &CanvasPlacement,
    viewport: ViewportTransform,
    state: &mut UiState,
    document: &Project,
    config: &AppConfig,
) -> Option<Vec<EditorAction>> {
    if !state.color_hand.is_out() {
        return None;
    }
    let controls = placement.controls;
    let button = controls.with_min_x(controls.right() - CROP_BUTTON_WIDTH);
    if overlay_button(
        ui,
        button,
        "Done",
        "Finish editing on the picture",
        true,
        config,
    )
    .clicked()
    {
        state.color_hand.put_away();
        return Some(Vec::new());
    }
    let context = ui.ctx().clone();
    let mut hand = std::mem::take(&mut state.color_hand);
    let mut adjusting = None;
    let at = document.shown_time(state.player.playhead());
    let followed = with_open_correction(&context, state, document, |correction| {
        let mut stage = Stage {
            response: ui.interact(
                placement.stage,
                ui.make_persistent_id("preview_color_hand"),
                Sense::drag(),
            ),
            frame: viewport.frame(),
            area: placement.stage,
            config,
            hand: &mut hand,
            adjusting: &mut adjusting,
            actions: Vec::new(),
        };
        stage
            .response
            .widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Color on the picture"));
        if clip_in_sight(document, correction.clip(), at).is_some() {
            stage.follow(ui, correction);
        } else {
            stage.hand.ask(None);
            stage.say(ui, OUT_OF_SIGHT);
        }
        stage.actions
    });
    // Открыли другую вкладку или эффект: вести больше нечего.
    if followed.is_none() {
        hand.put_away();
    }
    state.color_hand = hand;
    state.scopes.adjusting = adjusting.or(state.scopes.adjusting);
    followed
}

struct Stage<'a> {
    response: Response,
    frame: Rect,
    /// Видимая часть просмотра.
    area: Rect,
    config: &'a AppConfig,
    hand: &'a mut ColorHand,
    /// Прибор, на котором видно правку.
    adjusting: &'a mut Option<ScopeKind>,
    actions: Vec<EditorAction>,
}

impl Stage<'_> {
    fn follow(&mut self, ui: &Ui, correction: &OpenCorrection<'_>) {
        if let Some(input) = correction.input()
            && self.hand.look_through(input)
        {
            ui.ctx().request_repaint();
        }
        if self.response.drag_started()
            && let Some(at) = self.place(self.response.interact_pointer_pos())
        {
            self.hand.press(at);
        }
        if self.hand.hold().is_some() {
            self.pull(ui, correction);
        } else {
            self.hover(ui, correction);
        }
        if self.response.drag_stopped() {
            let has_edited = self.hand.hold().is_some_and(|hold| hold.has_edited);
            if has_edited {
                self.actions.push(EditorAction::CommitGesture);
            }
            self.hand.release();
        }
    }

    /// Рука ещё не нажала: видно, что она сдвинет.
    fn hover(&mut self, ui: &Ui, correction: &OpenCorrection<'_>) {
        let pointer = self.response.hover_pos();
        let at = self.place(pointer);
        self.hand.ask(at);
        let (Some(pointer), Some(_)) = (pointer, at) else {
            return;
        };
        ui.set_cursor_icon(CursorIcon::Crosshair);
        // Ответ отстаёт от мыши на кадр-другой, но подсказка от этого не мигает.
        self.ring(ui, pointer);
        let Some(Picked { color, .. }) = self.hand.picked() else {
            return;
        };
        match correction.take(color) {
            Ok(grip) => self.tell(ui, pointer, &grip, &grip.pulled(Pull::NONE)),
            Err(reason) => plate(ui, pointer, self.area, excuse(reason), self.config),
        }
    }

    fn pull(&mut self, ui: &Ui, correction: &OpenCorrection<'_>) {
        let Some(hold) = self.hand.hold().cloned() else {
            return;
        };
        let start = self.frame.lerp_inside(egui::Vec2::from(hold.at));
        self.ring(ui, start);
        let picked = self.hand.picked().filter(|it| it.at == hold.at);
        let grip = match (hold.grip, picked) {
            (Some(grip), _) => grip,
            (None, Some(picked)) => {
                let grip = correction.take(picked.color);
                if let Ok(grip) = &grip {
                    correction.show(grip);
                }
                self.hand.grip(grip.clone());
                grip
            }
            // Цвет ещё в пути. Рука может уже двигаться: путь считается от места нажатия.
            (None, None) => return,
        };
        let pointer = self.response.interact_pointer_pos().unwrap_or(start);
        let grip = match grip {
            Ok(grip) => grip,
            Err(reason) => {
                plate(ui, pointer, self.area, excuse(reason), self.config);
                return;
            }
        };
        ui.set_cursor_icon(CursorIcon::Grabbing);
        let path = pointer - start;
        let sideways = if ui.input(|input| input.modifiers.shift) {
            Sideways::Hue
        } else {
            Sideways::Saturation
        };
        let pulled = grip.pulled(Pull {
            up: past_slack(-path.y),
            right: past_slack(path.x),
            sideways,
        });
        if let Some(command) = correction.wear(&pulled.values) {
            if !hold.has_edited {
                self.actions.push(EditorAction::BeginGesture);
                self.hand.mark_edited();
            }
            self.actions.push(EditorAction::Command(command));
        }
        *self.adjusting = correction.scope(&grip);
        self.tell(ui, pointer, &grip, &pulled);
    }

    /// Место на кадре в долях его сторон. `None` — указатель вне кадра.
    fn place(&self, pointer: Option<Pos2>) -> Option<[f32; 2]> {
        let pointer = pointer.filter(|at| self.frame.intersect(self.area).contains(*at))?;
        let place = (pointer - self.frame.min) / self.frame.size();
        Some(place.into())
    }

    /// Кружок вокруг места, за которое взялись. Внутри он пуст: там виден сам цвет.
    fn ring(&self, ui: &Ui, at: Pos2) {
        let theme = &self.config.theme;
        let painter = ui.painter().with_clip_rect(self.area);
        let edge = Stroke::new(RING_WIDTH, theme.overlay_bg);
        painter.circle_stroke(at, RING + RING_WIDTH, edge);
        let rim = Stroke::new(RING_WIDTH, theme.overlay_text);
        painter.circle_stroke(at, RING, rim);
    }

    fn tell(&self, ui: &Ui, pointer: Pos2, grip: &ColorGrip, pulled: &Pulled) {
        let line = |arrow: &str, it: &Reading| format!("{arrow}  {}  {}", it.name, it.amount);
        let mut lines = vec![line("↕", &pulled.upright)];
        lines.extend(pulled.sideways.as_ref().map(|it| line("↔", it)));
        lines.extend(grip.turns_hue().then(|| HUE_HINT.to_owned()));
        plate(ui, pointer, self.area, &lines.join("\n"), self.config);
    }

    fn say(&self, ui: &Ui, text: &str) {
        if let Some(pointer) = self.response.hover_pos() {
            plate(ui, pointer, self.area, text, self.config);
        }
    }
}

const fn excuse(reason: NoGrip) -> &'static str {
    match reason {
        NoGrip::Colorless => COLORLESS,
        NoGrip::MissingKnobs => MISSING_KNOBS,
    }
}

/// Путь без первых [`SLACK`] точек. Скачка на их границе нет.
fn past_slack(path: f32) -> f32 {
    path.signum() * (path.abs() - SLACK).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shaking_hand_changes_nothing_and_then_moves_smoothly() {
        assert_eq!([0.0, 5.0, -8.0].map(past_slack), [0.0, 0.0, 0.0]);
        assert_eq!([10.0, -108.0].map(past_slack), [2.0, -100.0]);
    }
}
