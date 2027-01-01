//! Меню линии скорости: готовые скорости участка и форма перехода у точки.
use super::{SpeedLineView, speed_label};
use crate::editor::EditorAction;
use crate::model::{
    keyframe::{Easing, EasingPreset},
    project::Speed,
    speed_curve::{SpeedCurve, SpeedRamp},
};
use crate::ui::timeline::TimelineAction;
use crate::widgets::curve_editor::curve_editor;
use crate::widgets::deed;
use crate::widgets::menu::{MENU_WIDTH, menu_header, menu_marked_row, menu_row, menu_separator};
use egui::{Popup, PopupCloseBehavior, Response, SetOpenCommand, Ui};

const SECTION_SPEEDS: [f32; 7] = [0.1, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0];
/// Ход, который у перехода скорости имеет смысл. Рывок — это сведённые вместе ручки.
const RAMP_SHAPES: [EasingPreset; 4] = [
    EasingPreset::Linear,
    EasingPreset::SmoothStart,
    EasingPreset::SmoothFinish,
    EasingPreset::SmoothBoth,
];

/// Меню участка по правой кнопке.
pub(super) fn show_section(
    line: &SpeedLineView<'_>,
    section: usize,
    response: &Response,
    actions: &mut Vec<TimelineAction>,
) {
    // Указатель уедет к пунктам меню, а точка нужна там, где меню открыли.
    let clicked_at = response.id.with("clicked_at");
    if response.secondary_clicked()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let memory = |data: &mut egui::util::IdTypeMap| data.insert_temp(clicked_at, pointer.x);
        response.ctx.data_mut(memory);
    }
    let config = line.ctx.config;
    response.context_menu(|menu| {
        deed::leading(menu, &["clip.set_speeds"], |menu| {
            menu.set_min_width(MENU_WIDTH);
            menu_header(menu, "Speed", config);
            let current = line.curve().section_speed(section);
            for times in SECTION_SPEEDS {
                let Ok(speed) = Speed::from_multiplier(times) else {
                    continue;
                };
                let marked = current == Some(speed);
                if menu_marked_row(menu, &speed_label(speed), marked, config).clicked() {
                    line.apply(&line.curve().with_section_speed(section, speed), actions);
                    menu.close();
                }
            }
            menu_separator(menu, config);
            if menu_row(menu, "Add speed point here", config).clicked() {
                let x = menu.ctx().data(|data| data.get_temp::<f32>(clicked_at));
                if let Some(x) = x {
                    line.add_point(x, actions);
                }
                menu.close();
            }
            if !line.curve().is_normal() && menu_row(menu, "Reset speed", config).clicked() {
                line.apply(&Speed::NORMAL.into(), actions);
                menu.close();
            }
        });
    });
}

/// Меню точки по любой кнопке: форма перехода и удаление.
pub(super) fn show_point(
    line: &SpeedLineView<'_>,
    point: usize,
    response: &Response,
    actions: &mut Vec<TimelineAction>,
) {
    let popup = Popup::context_menu(response);
    let popup = if response.clicked() {
        popup.open_memory(SetOpenCommand::Bool(true))
    } else {
        popup
    };
    let config = line.ctx.config;
    popup
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|menu| {
            deed::leading(menu, &["clip.set_speeds"], |menu| {
                menu.set_min_width(MENU_WIDTH);
                menu.spacing_mut().item_spacing.y = 2.0;
                menu_header(menu, "Speed point", config);
                if line.changes_at(point) {
                    shape_rows(menu, line, point, actions);
                    menu_separator(menu, config);
                }
                if menu_row(menu, "Delete speed point", config).clicked() {
                    line.apply(&line.curve().without_point(point), actions);
                    menu.close();
                }
            });
        });
}

fn shape_rows(
    menu: &mut Ui,
    line: &SpeedLineView<'_>,
    point: usize,
    actions: &mut Vec<TimelineAction>,
) {
    let config = line.ctx.config;
    let Some(ramp) = line.curve().points().get(point).map(|point| point.ramp) else {
        return;
    };
    let shaped = |easing: Easing| -> SpeedCurve {
        line.curve().with_ramp(point, SpeedRamp { easing, ..ramp })
    };
    for shape in RAMP_SHAPES {
        let marked = ramp.easing.preset() == Some(shape);
        if menu_marked_row(menu, shape.label(), marked, config).clicked() {
            line.apply(&shaped(shape.easing()), actions);
        }
    }
    let edit = curve_editor(menu, ramp.easing, MENU_WIDTH, config);
    let handles = &edit.handles;
    if handles.iter().any(|handle| handle.drag_started()) {
        actions.push(EditorAction::BeginGesture.into());
    }
    if let Some(easing) = edit.changed {
        line.preview(&shaped(easing), actions);
    }
    if handles.iter().any(|handle| handle.drag_stopped()) {
        actions.push(EditorAction::CommitGesture.into());
    }
}
