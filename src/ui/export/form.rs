//! Поля окна экспорта: куда, какой отрезок и в каком виде записать.

use std::path::PathBuf;

use egui::{Align, ComboBox, Layout, Response, TextEdit, Ui, Vec2};

use super::ExportUiAction;
use super::draft::{ExportDraft, format_seconds};
use super::secondary_button;
use crate::config::AppConfig;
use crate::export::{ExportFormat, ExportQuality};
use crate::model::project::Project;
use crate::model::settings::FrameRate;
use crate::widgets::{button::toggle_button, control::Selection};
use media_engine::reshape::SpareSpace;

/// Все подписи одной ширины: поля стоят ровным столбцом.
const CAPTION_WIDTH: f32 = 76.0;
/// Высота ряда не меньше высоты кнопки и списка, иначе подпись и поле стоят на разной высоте.
const ROW_HEIGHT: f32 = 26.0;
const GROUP_GAP: f32 = 16.0;
const TIME_WIDTH: f32 = 74.0;
const SIDE_WIDTH: f32 = 56.0;
const RATE_WIDTH: f32 = 84.0;
/// Все частоты видны сразу, без прокрутки.
const RATE_LIST_HEIGHT: f32 = 280.0;

pub(super) fn show(
    ui: &mut Ui,
    draft: &mut ExportDraft,
    config: &AppConfig,
    project: &Project,
    actions: &mut Vec<ExportUiAction>,
) {
    let secondary = config.theme.text_secondary;
    row(ui, "File", config, |row| {
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            if secondary_button(right, "Choose…", config).clicked() {
                actions.push(ExportUiAction::ChooseFile {
                    suggested: PathBuf::from(draft.output.trim()),
                });
            }
            text_field(right, &mut draft.output, f32::INFINITY);
        });
    });
    row(ui, "Range", config, |row| {
        text_field(row, &mut draft.start.text, TIME_WIDTH);
        row.colored_label(secondary, "to");
        text_field(row, &mut draft.end.text, TIME_WIDTH);
        let whole = format_seconds(project.content_duration());
        row.colored_label(secondary, format!("of {whole} seconds"));
    });
    if draft.frames.len() > 1 {
        row(ui, "Formats", config, |row| frames(row, draft, config));
    }
    row(ui, "Frame", config, |row| {
        if draft.chosen().len() > 1 {
            text_field(row, &mut draft.scale, SIDE_WIDTH);
            row.colored_label(secondary, "% of each frame");
        } else {
            text_field(row, &mut draft.width, SIDE_WIDTH);
            row.colored_label(secondary, "×");
            text_field(row, &mut draft.height, SIDE_WIDTH);
            row.colored_label(secondary, "px");
        }
        row.add_space(GROUP_GAP);
        frame_rate(row, "export_frame_rate", &mut draft.frame_rate);
        row.colored_label(secondary, "fps");
    });
    if draft.changes_shape() {
        row(ui, "", config, |row| spare_space(row, draft, config));
    }
    row(ui, "Format", config, |row| {
        format_and_quality(row, draft, config)
    });
}

/// Каждый выбранный кадр становится отдельным файлом.
fn frames(ui: &mut Ui, draft: &mut ExportDraft, config: &AppConfig) {
    let mut toggled = None;
    egui::ScrollArea::horizontal().show(ui, |line| {
        for (index, frame) in draft.frames.iter().enumerate() {
            let is_on = Selection::of(frame.is_chosen);
            let chip = toggle_button(line, &frame.name, is_on, config);
            if chip
                .on_hover_text("Each chosen format is its own file")
                .clicked()
            {
                toggled = Some(index);
            }
        }
    });
    if let Some(index) = toggled {
        draft.toggle(index);
    }
}

/// У файла другие пропорции: картинку не сплющивают, а спрашивают, чем занять место.
fn spare_space(ui: &mut Ui, draft: &mut ExportDraft, config: &AppConfig) {
    let choices = [
        (SpareSpace::Bars, "Black bars"),
        (SpareSpace::Crop, "Crop to fill"),
    ];
    for (spare, label) in choices {
        let is_on = Selection::of(draft.spare == spare);
        if toggle_button(ui, label, is_on, config).clicked() {
            draft.spare = spare;
        }
    }
    let note = "The file has another shape than the frame.";
    ui.colored_label(config.theme.text_secondary, note);
}

/// Ряд формы: подпись и поля на одной средней линии.
pub(in crate::ui) fn row(
    ui: &mut Ui,
    caption: &str,
    config: &AppConfig,
    fields: impl FnOnce(&mut Ui),
) {
    ui.allocate_ui_with_layout(
        Vec2::new(ui.available_width(), ROW_HEIGHT),
        Layout::left_to_right(Align::Center),
        |row| {
            row.spacing_mut().interact_size.y = ROW_HEIGHT;
            row.allocate_ui_with_layout(
                Vec2::new(CAPTION_WIDTH, ROW_HEIGHT),
                Layout::left_to_right(Align::Center),
                |cell| {
                    cell.set_min_width(CAPTION_WIDTH);
                    cell.colored_label(config.theme.text_secondary, caption);
                },
            );
            fields(row);
        },
    );
}

/// Однострочное поле высотой с кнопку.
pub(in crate::ui) fn text_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    ui.add(
        TextEdit::singleline(text)
            .desired_width(width)
            .min_size(Vec2::new(0.0, ROW_HEIGHT))
            .vertical_align(Align::Center),
    )
}

/// Частоту выбирают из употребительных. Необычная частота проекта остаётся первой в списке.
pub(in crate::ui) fn frame_rate(ui: &mut Ui, id: &str, chosen: &mut FrameRate) {
    let unusual = (!FrameRate::common().any(|rate| rate == *chosen)).then_some(*chosen);
    ComboBox::from_id_salt(id)
        .selected_text(chosen.label())
        .width(RATE_WIDTH)
        .height(RATE_LIST_HEIGHT)
        .show_ui(ui, |menu| {
            for rate in unusual.into_iter().chain(FrameRate::common()) {
                menu.selectable_value(chosen, rate, rate.label());
            }
        });
}

fn format_and_quality(ui: &mut Ui, draft: &mut ExportDraft, config: &AppConfig) {
    let mut format = draft.format;
    ComboBox::from_id_salt("export_format")
        .selected_text(format.label())
        .show_ui(ui, |menu| {
            for choice in ExportFormat::ALL {
                menu.selectable_value(&mut format, choice, choice.label());
            }
        });
    if format != draft.format {
        draft.set_format(format);
    }
    ui.add_space(GROUP_GAP);
    ui.colored_label(config.theme.text_secondary, "Quality");
    ComboBox::from_id_salt("export_quality")
        .selected_text(draft.quality.label())
        .show_ui(ui, |menu| {
            for choice in ExportQuality::ALL {
                menu.selectable_value(&mut draft.quality, choice, choice.label());
            }
        });
    ui.add_space(GROUP_GAP);
    ui.checkbox(&mut draft.include_audio, "Include audio");
}
