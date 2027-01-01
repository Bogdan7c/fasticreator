//! «По одному на строку»: правая половина открытой таблицы. Какая колонка куда идёт, как выглядит строка, что
//! с ней не так и кнопка, которая делает.
use super::RowAction;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    model::{
        outside::OutsideValue,
        per_row::{NameTemplate, Trouble, usual_template},
        table::Table,
    },
    state::row_maker::{RowMaker, RowPlan, RowsBecome},
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button, list_button, toggle_button},
        chrome::{IconButtonSpec, icon_button_with},
        control::{Availability, Selection},
        icons::IconKind,
        menu::{menu_marked_row, menu_separator},
        segmented::segmented,
    },
};
use egui::{Align, Layout, Popup, RichText, ScrollArea, TextEdit, Ui, Vec2};
use std::{collections::BTreeSet, path::PathBuf};

const MODES_WIDTH: f32 = 300.0;
const LABEL_WIDTH: f32 = 110.0;
const ROW_HEIGHT: f32 = 26.0;
/// Высота низа панели: итог и кнопка стоят на месте, сколько бы замечаний ни было.
const FOOTER: f32 = 44.0;
/// Больше замечаний списком не читают, а рисовать тысячи строк каждый кадр незачем.
const LISTED_TROUBLES: usize = 40;
const AS_IS: &str = "As it is";

/// `plan: None` — выделенной графики с ручками нет.
pub(super) fn show(
    ui: &mut Ui,
    maker: &mut RowMaker,
    plan: Option<&RowPlan>,
    config: &AppConfig,
    table: &Table,
    actions: &mut Vec<RowAction>,
) {
    let secondary = config.theme.text_secondary;
    ui.horizontal(|row| {
        row.label(fonts::strong(
            "Make one per row",
            13.0,
            config.theme.text_primary,
        ));
        row.add_space(8.0);
        let size = Vec2::new(MODES_WIDTH.min(row.available_width()), ROW_HEIGHT);
        row.allocate_ui(size, |place| {
            let modes = [
                (RowsBecome::Clips, "Clips on the timeline"),
                (RowsBecome::Videos, "Separate videos"),
            ];
            segmented(place, &modes, &mut maker.turns_into, config);
        });
    });
    ui.add_space(6.0);
    let Some(plan) = plan else {
        ui.colored_label(
            secondary,
            "Select a graphic with a title or a picture inside, and every row of this table becomes a copy of it.",
        );
        return;
    };
    let room = (ui.available_height() - FOOTER).max(0.0);
    ScrollArea::vertical()
        .id_salt("table_rows")
        .max_height(room)
        .auto_shrink([false, false])
        .show(ui, |list| {
            fields(list, maker, plan, config, table);
            if maker.turns_into == RowsBecome::Videos {
                template(list, maker, plan, config, table);
            }
            list.add_space(6.0);
            walker(list, maker, plan, config, table);
            troubles(list, maker, plan, config, actions);
        });
    footer(ui, maker, plan, config, actions);
}

/// Ручка графики и колонка, из которой она берёт своё.
fn fields(ui: &mut Ui, maker: &mut RowMaker, plan: &RowPlan, config: &AppConfig, table: &Table) {
    let columns = table.sheet().columns();
    for field in &plan.fields {
        ui.horizontal(|row| {
            caption(row, &field.knob.name, config);
            let shown = field.column.and_then(|column| columns.get(column));
            let shown = shown.map_or(AS_IS, String::as_str);
            let button = list_button(row, shown, config);
            let mut choose = |column: Option<String>| {
                maker.choose(table.id(), plan.clip, field.knob.id, column);
            };
            Popup::menu(&button).show(|menu| {
                for (index, name) in columns.iter().enumerate() {
                    if menu_marked_row(menu, name, field.column == Some(index), config).clicked() {
                        choose(Some(name.clone()));
                    }
                }
                menu_separator(menu, config);
                if menu_marked_row(menu, AS_IS, field.column.is_none(), config).clicked() {
                    choose(None);
                }
            });
        });
    }
}

fn caption(row: &mut Ui, text: &str, config: &AppConfig) {
    let size = Vec2::new(LABEL_WIDTH, ROW_HEIGHT);
    row.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |column| {
        column.set_min_width(LABEL_WIDTH);
        let text = RichText::new(text).color(config.theme.text_secondary);
        column.add(egui::Label::new(text).truncate().selectable(false));
    });
}

/// Образец имён файлов и то, что из него выходит.
fn template(ui: &mut Ui, maker: &mut RowMaker, plan: &RowPlan, config: &AppConfig, table: &Table) {
    let usual = usual_template(&plan.fields, table);
    let mut typed = maker.template.clone().unwrap_or_else(|| usual.clone());
    ui.horizontal(|row| {
        caption(row, "File names", config);
        let width = (row.available_width() * 0.5).max(120.0);
        let field = row.add(TextEdit::singleline(&mut typed).desired_width(width));
        field.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "File names")
        });
        if field.changed() {
            // Стёртый образец — это снова обычный.
            maker.template = (!typed.trim().is_empty() && typed != usual).then(|| typed.clone());
        }
        field.on_hover_text(
            "A column name in braces is replaced by the cell, {#} by the number of the row",
        );
        let example = maker.shown.or_else(|| plan.ready().next()).unwrap_or(0);
        let name = NameTemplate::new(&typed).names(table, std::iter::once(example));
        if let Some(name) = name.first() {
            row.colored_label(config.theme.text_secondary, format!("→ {name}"));
        }
    });
}

/// Листает строки: плеер показывает ту, что выбрана.
fn walker(ui: &mut Ui, maker: &mut RowMaker, plan: &RowPlan, config: &AppConfig, table: &Table) {
    let total = plan.total;
    if total == 0 {
        ui.colored_label(config.theme.text_secondary, "The table has no rows yet.");
        return;
    }
    ui.horizontal(|row| {
        let shown = maker.shown;
        let back = shown.and_then(|row| row.checked_sub(1));
        let next = Some(shown.map_or(0, |row| row + 1)).filter(|next| *next < total);
        for (icon, label, to) in [
            (IconKind::StepBack, "Previous row", back),
            (IconKind::StepForward, "Next row", next),
        ] {
            let state = if to.is_some() {
                Availability::enabled()
            } else {
                Availability::disabled("There are no more rows")
            };
            let spec = IconButtonSpec {
                size: ROW_HEIGHT,
                kind: icon,
                color: config.theme.text_primary,
                selection: Selection::Normal,
                tooltip: label,
            };
            if icon_button_with(row, spec, state, config).clicked() {
                maker.shown = to;
            }
        }
        let Some(shown) = maker.shown else {
            let words = format!("See each of {total} rows in the player");
            row.colored_label(config.theme.text_secondary, words);
            return;
        };
        let name = name_of(plan, table, shown);
        let words = format!("Row {} of {total}{name}", shown + 1);
        row.label(fonts::strong(&words, 12.0, config.theme.text_primary));
        row.colored_label(config.theme.text_secondary, "the player shows this row");
        if toggle_button(row, "Stop", Selection::Normal, config).clicked() {
            maker.shown = None;
        }
    });
}

/// Первый текст строки: по нему её узнают.
fn name_of(plan: &RowPlan, table: &Table, row: usize) -> String {
    let words = plan.fields.iter().find_map(|field| match field.knob.home {
        OutsideValue::Words(_) => field.column,
        _ => None,
    });
    let name = table.sheet().cell(row, words.unwrap_or(0)).trim();
    if name.is_empty() {
        String::new()
    } else {
        format!(" — {name}")
    }
}

fn troubles(
    ui: &mut Ui,
    maker: &mut RowMaker,
    plan: &RowPlan,
    config: &AppConfig,
    actions: &mut Vec<RowAction>,
) {
    let theme = &config.theme;
    let all = || plan.rows.iter().flat_map(|fill| &fill.troubles);
    let outside: BTreeSet<PathBuf> = all()
        .filter_map(|trouble| match trouble {
            Trouble::PictureOutside { file } => Some(file.clone()),
            _ => None,
        })
        .collect();
    if !outside.is_empty() {
        ui.horizontal(|row| {
            let words = match outside.len() {
                1 => "1 picture is not in the library yet".to_owned(),
                count => format!("{count} pictures are not in the library yet"),
            };
            row.colored_label(theme.conflict, words);
            if toggle_button(row, "Import", Selection::Normal, config)
                .leads_to(&["media.import"])
                .clicked()
            {
                actions.push(RowAction::Import(outside.into_iter().collect()));
            }
        });
    }
    let rows = plan.rows.iter().enumerate();
    let mut told = rows.flat_map(|(number, fill)| {
        let troubles = fill.troubles.iter();
        troubles.filter_map(move |trouble| Some((number, trouble, words_of(trouble)?)))
    });
    for (number, trouble, words) in told.by_ref().take(LISTED_TROUBLES) {
        let color = if trouble.stops_the_row() {
            theme.conflict
        } else {
            theme.text_secondary
        };
        ui.horizontal(|row| {
            row.colored_label(color, format!("Row {}: {words}", number + 1));
            if let Trouble::PictureMissing { file } = trouble
                && toggle_button(row, "Choose…", Selection::Normal, config)
                    .leads_to(&["media.import"])
                    .clicked()
            {
                actions.push(RowAction::Locate(file.clone()));
            }
            let is_shown = Selection::of(maker.shown == Some(number));
            if toggle_button(row, "Show", is_shown, config).clicked() {
                maker.shown = Some(number);
            }
        });
    }
    let rest = told.count();
    if rest > 0 {
        ui.colored_label(theme.text_secondary, format!("and {rest} more like these"));
    }
}

/// `None` — об этом уже сказано одной общей строкой.
fn words_of(trouble: &Trouble) -> Option<String> {
    Some(match trouble {
        Trouble::Shrinks { knob, percent } => {
            format!("“{knob}” does not fit, it will shrink to {percent}%")
        }
        Trouble::BeyondFrame { knob } => format!("“{knob}” goes beyond the frame"),
        Trouble::Empty { knob } => format!("“{knob}” is empty"),
        Trouble::PictureMissing { file } => format!("{file} is missing"),
        Trouble::PictureUnseen { file } => format!("Looking for {file}\u{2026}"),
        Trouble::PictureOutside { .. } => return None,
        Trouble::TwoWays { cell, .. } => format!("{cell} can mean two numbers, choose above"),
        Trouble::SpreadsheetError { cell, .. } => format!("{cell} is an error of the spreadsheet"),
        Trouble::Unreadable { knob, cell } => format!("“{cell}” does not suit “{knob}”"),
    })
}

fn footer(
    ui: &mut Ui,
    maker: &RowMaker,
    plan: &RowPlan,
    config: &AppConfig,
    actions: &mut Vec<RowAction>,
) {
    let ready = plan.ready().count();
    let is_matched = plan.fields.iter().any(|field| field.column.is_some());
    let state = if !plan.is_checked() {
        Availability::disabled("The rows are still being checked")
    } else if !is_matched {
        Availability::disabled("Choose a column for at least one field first")
    } else if ready == 0 {
        Availability::disabled("No row can be made yet")
    } else {
        Availability::enabled()
    };
    ui.add_space(6.0);
    ui.horizontal(|row| {
        let plural = if ready == 1 { "" } else { "s" };
        let (label, action, name) = match maker.turns_into {
            RowsBecome::Clips => (
                format!("Make {ready} clip{plural}"),
                RowAction::MakeClips,
                "graphic.place_rows",
            ),
            RowsBecome::Videos => (
                format!("Make {ready} video{plural}…"),
                RowAction::MakeVideos,
                "export.video",
            ),
        };
        let make = labelled_button(row, None, &label, ButtonLook::Accent, state, config);
        if make.leads_to(&[name]).clicked() {
            actions.push(action);
        }
        let skipped = plan.rows.len() - ready;
        let words = if !plan.is_checked() {
            format!("Checked {} of {} rows", plan.rows.len(), plan.total)
        } else if skipped > 0 {
            "A row with a problem is skipped, the rest are made".to_owned()
        } else {
            String::new()
        };
        row.colored_label(config.theme.text_secondary, words);
    });
}

/// Таблица, для которой панель имеет смысл: в ней есть хоть одна колонка.
pub(super) fn is_offered(table: &Table) -> bool {
    !table.sheet().columns().is_empty()
}
