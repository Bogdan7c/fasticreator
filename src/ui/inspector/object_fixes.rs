//! Правка вырезанного предмета руками: чем править, какой кистью и какие кадры уже поправлены.
use super::{
    masks::MaskRequest,
    rows::{
        DragLifecycle, Edits, Home, NumberRowSpec, RIGHT_MARGIN, ROW_HEIGHT, TypedRange,
        label_column, number_row,
    },
    selection_view::PropertyValue,
};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    model::mask::Mask,
    state::object_fix::{FixTool, ObjectFixing},
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::SliderScale,
        control::Availability,
        segmented::{self, segmented},
    },
    workspace::ObjectMaskSettings,
};
use egui::{Align, Layout, Ui, Vec2};

const HINT: &str = "Fix what the network got wrong. A fix works until the next fixed frame.";
const TITLE_HINT: &str = "The object stays in front of the letters";
const BRUSH_HINT: &str = "Brush width in percent of the frame height";
const SNAP_HINT: &str =
    "How far from the dragged line the real edge is looked for. 0 leaves the line where you put it";

/// Ряды правки. У остальных масок не рисует ничего. `note` — как идёт счёт: место для него есть всегда.
pub(super) fn fix_rows(
    ui: &mut Ui,
    config: &AppConfig,
    mask: &Mask,
    fixing: &ObjectFixing,
    note: Option<String>,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(object) = mask.object() else {
        return;
    };
    ui.add_space(4.0);
    let size = Vec2::new(ui.available_width(), ROW_HEIGHT);
    let title = ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        label_column(row, "Fix by hand", config);
        if let Some(note) = note {
            row.colored_label(config.theme.text_secondary, note);
        }
    });
    title.response.on_hover_text(HINT);
    let mut tool = fixing.tool();
    ui.scope(|ui| {
        if !availability.is_enabled() {
            ui.disable();
        }
        let width = (ui.available_width() - RIGHT_MARGIN).max(0.0);
        ui.allocate_ui(Vec2::new(width, segmented::HEIGHT), |place| {
            let tools = [
                FixTool::Add,
                FixTool::Remove,
                FixTool::Hair,
                FixTool::Outline,
            ];
            let mut choices = vec![(None, "Off")];
            choices.extend(tools.map(|tool| (Some(tool), tool.label())));
            segmented(place, &choices, &mut tool, config);
        });
    });
    if tool != fixing.tool() {
        edits.mask = Some(MaskRequest::TakeFixTool(tool));
    }
    match fixing.tool() {
        None => {}
        Some(FixTool::Outline) => {
            let limits = ObjectMaskSettings::SNAPPINGS;
            let usual = ObjectMaskSettings::default().snapping;
            let row = (
                "Snapping",
                SNAP_HINT,
                limits,
                usual,
                fixing.scene.snap * 100.0,
            );
            let wanted = deed::about(ui, ["object_masks.snapping"], |ui| {
                deed::leading(ui, &["settings.set"], |ui| {
                    percent_row(ui, config, row, availability)
                })
            });
            if let Some(percent) = wanted {
                edits.mask = Some(MaskRequest::SetEdgeSnapping(percent));
            }
        }
        Some(FixTool::Add | FixTool::Remove | FixTool::Hair) => {
            let limits = ObjectMaskSettings::BRUSHES;
            let usual = ObjectMaskSettings::default().brush;
            let row = (
                "Brush",
                BRUSH_HINT,
                limits,
                usual,
                fixing.scene.reach * 200.0,
            );
            let wanted = deed::about(ui, ["object_masks.brush"], |ui| {
                deed::leading(ui, &["settings.set"], |ui| {
                    percent_row(ui, config, row, availability)
                })
            });
            if let Some(percent) = wanted {
                edits.mask = Some(MaskRequest::SetFixBrush(percent));
            }
        }
    }
    if !object.fixes.is_empty() {
        fixed_frames(ui, config, mask, fixing, availability, edits);
    }
}

/// Титр за предметом одной кнопкой.
pub(super) fn title_row(
    ui: &mut Ui,
    config: &AppConfig,
    mask: &Mask,
    availability: Availability,
    edits: &mut Edits,
) {
    if mask.object().is_none() {
        return;
    }
    let label = "Put a title behind";
    let button = labelled_button(ui, None, label, ButtonLook::Raised, availability, config)
        .leads_to(&["title.put_behind"]);
    if button.on_hover_text(TITLE_HINT).clicked() {
        edits.mask = Some(MaskRequest::PutTitleBehind(mask.id()));
    }
}

type PercentRow = (
    &'static str,
    &'static str,
    std::ops::RangeInclusive<f32>,
    f32,
    f32,
);

/// Настройка инструмента, а не документа: в историю правок она не попадает.
fn percent_row(
    ui: &mut Ui,
    config: &AppConfig,
    (label, hint, limits, usual, shown): PercentRow,
    availability: Availability,
) -> Option<f32> {
    let row = ui.scope(|ui| {
        let spec = NumberRowSpec {
            label,
            id_salt: label,
            range: limits,
            typed: TypedRange::AsSlider,
            suffix: "%",
            decimals: 1,
            step: 0.1,
            scale: SliderScale::Linear,
            home: Home::At(usual),
        };
        let shown = PropertyValue::Single(shown);
        number_row(
            ui,
            config,
            spec,
            shown,
            availability,
            &mut DragLifecycle::default(),
        )
    });
    row.response.on_hover_text(hint);
    row.inner.value
}

/// Поправленные кадры: перейти к соседнему и снять правку с того, на котором стоит плеер.
fn fixed_frames(
    ui: &mut Ui,
    config: &AppConfig,
    mask: &Mask,
    fixing: &ObjectFixing,
    availability: Availability,
    edits: &mut Edits,
) {
    let Some(object) = mask.object() else {
        return;
    };
    let count = object.fixes.len();
    let here = fixing.scene.fix;
    let size = Vec2::new(ui.available_width(), segmented::HEIGHT);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |row| {
        let text = match here {
            Some(number) => format!("Fix {} of {count}", number + 1),
            None if count == 1 => "1 fixed frame".to_owned(),
            None => format!("{count} fixed frames"),
        };
        label_column(row, &text, config);
        let mut button = |label, is_possible: bool| {
            let state = if is_possible {
                availability
            } else {
                Availability::disabled("There is no such fix")
            };
            labelled_button(row, None, label, ButtonLook::Raised, state, config).clicked()
        };
        // Без кадра под плеером обе стрелки ведут к ближайшей правке с нужной стороны.
        let (before, after) = fixing.scene.fixes_around;
        if button("Previous", before.is_some())
            && let Some(number) = before
        {
            edits.mask = Some(MaskRequest::GoToFix(mask.id(), number));
        }
        if button("Next", after.is_some())
            && let Some(number) = after
        {
            edits.mask = Some(MaskRequest::GoToFix(mask.id(), number));
        }
        if let Some(number) = here
            && button("Undo fix", true)
        {
            edits.mask = Some(MaskRequest::RemoveFix(mask.id(), number));
        }
    });
}
