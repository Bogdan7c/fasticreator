//! Маска по цвету в просмотре: щелчок по цвету берёт его, протяжка захватывает и далёкие цвета,
//! Shift добавляет ещё один.
use super::pick_ring::PickArea;
use crate::widgets::hand::hand_modifiers;
use crate::{
    config::AppConfig,
    editor::{
        EditorAction,
        color_pick::{PickMode, picked_range},
        mask_edit::{MaskChange, commands_for_mask},
        style_edit::EditMoment,
    },
    engine::{ToolInput, Unapplied},
    model::{
        mask::{Mask, MaskOwner},
        project::{Clip, Project},
    },
    state::{
        UiState,
        mask_tool::{ColorPick, MaskTool},
    },
    ui::scopes::plate,
};
use egui::{CursorIcon, Response, Ui};

/// Протяжка такой длины захватывает всё, что можно.
const LONGEST_PULL: f32 = 260.0;
/// Рука дрожит: щелчок остаётся щелчком.
const SLACK: f32 = 6.0;
const HINT: &str = "Click a color to select it\nDrag to take in more\nShift adds a color";

/// Маска по цвету, которую правят, и клип с её эффектом.
pub(super) struct ColorMask<'a> {
    pub(super) document: &'a Project,
    pub(super) clip: &'a Clip,
    pub(super) mask: &'a Mask,
    pub(super) moment: EditMoment,
}

pub(super) fn follow(
    ui: &Ui,
    response: &Response,
    area: PickArea,
    state: &mut UiState,
    edited: &ColorMask<'_>,
    config: &AppConfig,
) -> Vec<EditorAction> {
    let mut actions = Vec::new();
    if let Some(input) = edited.input()
        && state.mask_tool.eye.look_through(input)
    {
        ui.ctx().request_repaint();
    }
    // Нажатие считается сразу, не дожидаясь, протяжка это или щелчок.
    let pressed =
        response.is_pointer_button_down_on() && ui.input(|input| input.pointer.primary_pressed());
    if pressed && let Some(at) = area.place(response.interact_pointer_pos()) {
        let mode = if ui.input(hand_modifiers).shift {
            PickMode::Extend
        } else {
            PickMode::Replace
        };
        state.pick_mask_color(ColorPick {
            mask: edited.mask.id(),
            at,
            path: 0.0,
            color: None,
            before: edited.look().values,
            mode,
            has_edited: false,
        });
    }
    let tool = &mut state.mask_tool;
    if tool.pick().is_none() {
        let pointer = response.hover_pos();
        let at = area.place(pointer);
        tool.eye.ask(at);
        if let (Some(pointer), Some(_)) = (pointer, at) {
            ui.set_cursor_icon(CursorIcon::Crosshair);
            area.ring(ui, pointer, config);
            plate(ui, pointer, area.visible, HINT, config);
        }
        return actions;
    }
    pull(ui, response, area, tool, edited, &mut actions, config);
    actions
}

/// Ведёт начатое нажатие. Цвет приходит с видеокарты позже него, поэтому и отпущенная кнопка
/// ещё ждёт ответа.
fn pull(
    ui: &Ui,
    response: &Response,
    area: PickArea,
    tool: &mut MaskTool,
    edited: &ColorMask<'_>,
    actions: &mut Vec<EditorAction>,
    config: &AppConfig,
) {
    let picked = tool.eye.picked();
    let Some(pick) = tool.pick_mut() else {
        return;
    };
    let start = area.show(pick.at);
    area.ring(ui, start, config);
    let answered = picked.filter(|it| it.at == pick.at).map(|it| it.color);
    pick.color = pick.color.or(answered);
    let is_held = ui.input(|input| input.pointer.primary_down());
    if let Some(pointer) = response.interact_pointer_pos().filter(|_| is_held) {
        pick.path = (pointer.distance(start) - SLACK).max(0.0);
    }
    let Some(color) = pick.color else {
        return;
    };
    let reach = pick.path / LONGEST_PULL;
    let values = picked_range(&pick.before, color, reach, pick.mode);
    let change = MaskChange {
        values,
        contour: None,
    };
    // Маску могли сменить под рукой: тогда нажатие относилось не к ней.
    let commands = if pick.mask == edited.mask.id() {
        commands_for_mask(edited.clip, pick.mask, edited.moment, &change)
    } else {
        Vec::new()
    };
    if !commands.is_empty() {
        if !pick.has_edited {
            pick.has_edited = true;
            actions.push(EditorAction::BeginGesture);
        }
        actions.extend(commands.into_iter().map(EditorAction::Command));
    }
    if !is_held && tool.finish_gesture() {
        actions.push(EditorAction::CommitGesture);
    }
}

impl ColorMask<'_> {
    fn look(&self) -> crate::model::mask::MaskLook {
        self.mask.look_at(self.clip.local_time(self.moment.at()))
    }

    /// Картинка, у которой маска берёт цвет: перед её эффектом.
    fn input(&self) -> Option<ToolInput> {
        let mut masks = self.clip.all_masks();
        let (owner, _) = masks.find(|(_, mask)| mask.id() == self.mask.id())?;
        let MaskOwner::Effect(effect) = owner else {
            return None;
        };
        let whole = Unapplied::WholeEffect;
        Some(ToolInput::new(
            self.document,
            self.clip.id(),
            Some(effect),
            whole,
        ))
    }
}
