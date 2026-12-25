//! Диаграмма в инспекторе: откуда числа, что подписано, размеры и появление.
//!
//! Каждая строка меняет настройки целиком ([`ChartSpec`]): остальное пересобирает модель.
use super::{
    rows::{
        Edits, Home, NumberRowSpec, RIGHT_MARGIN, ROW_HEIGHT, TypedRange, choice_row, combo_row,
        details_open, label_column, number_row, section_header, switch_header,
    },
    selection_view::{InspectorSelection, PropertyValue},
};
use crate::{
    config::AppConfig,
    editor::{CompoundEdit, EditorCommand},
    model::{
        chart::{
            Chart, ChartKind, ChartLabels, ChartOrder, ChartSpec, GAP_LIMITS, Growth, MOST_PARTS,
            SIZE_LIMITS, TEXT_LIMITS, spoiled_rows,
        },
        ids::CompoundId,
        project::{Clip, Project},
        table::Table,
        time::{TICKS_PER_SECOND, Time},
    },
    ui::editor_request::EditorActionRequest,
    widgets::{
        chrome::SliderScale,
        control::Availability,
        menu::{menu_marked_row, menu_separator},
    },
};
use egui::{Align, TextEdit, Ui};
use sheets::{DecimalMark, Decimals, Grouping, NumberFormat, ShortNames};
use std::ops::RangeInclusive;

/// Число, на котором показаны виды записи: в нём есть и тройки, и дробь.
const SAMPLE_NUMBER: f64 = 1_234_567.5;
/// Больше строк с ошибкой поимённо не перечисляют.
const NAMED_ROWS: usize = 4;
/// Размах ползунков: набрать руками можно больше.
const SIZE_SLIDER: RangeInclusive<f32> = 100.0..=1920.0;
const THICKNESS_SLIDER: RangeInclusive<f32> = 4.0..=200.0;
const GAP_SLIDER: RangeInclusive<f32> = 0.0..=120.0;
const TEXT_SLIDER: RangeInclusive<f32> = 12.0..=120.0;
const GROW_SLIDER: RangeInclusive<f32> = 0.1..=5.0;
const STEP_SLIDER: RangeInclusive<f32> = 0.0..=1.0;
const GROW_LIMITS: RangeInclusive<f32> = 0.01..=60.0;
const STEP_LIMITS: RangeInclusive<f32> = 0.0..=60.0;
/// Появление, которое включают переключателем у диаграммы без него.
const USUAL_GROWTH: Growth = Growth {
    length: Time::from_ticks(TICKS_PER_SECOND * 4 / 5),
    step: Time::from_ticks(TICKS_PER_SECOND / 10),
};

/// Раздел виден, только если выделен один клип с диаграммой.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    document: &Project,
    availability: Availability,
    edits: &mut Edits,
) {
    let compound = selection.single_clip().and_then(Clip::compound);
    let Some(known) = compound.and_then(|id| document.compound(id)) else {
        return;
    };
    let Some(chart) = known.chart() else {
        return;
    };
    let mut panel = ChartPanel {
        config,
        availability,
        document,
        compound: known.id(),
        spec: chart.spec.clone(),
        edits,
    };
    panel.numbers(ui, chart);
    panel.look(ui);
    panel.growth(ui);
    panel.finish(&chart.spec);
}

struct ChartPanel<'a> {
    config: &'a AppConfig,
    availability: Availability,
    document: &'a Project,
    compound: CompoundId,
    /// Настройки, какими они станут после этого кадра.
    spec: ChartSpec,
    edits: &'a mut Edits,
}

impl ChartPanel<'_> {
    /// Правка уходит одна, сколько бы строк ни поменялось.
    fn finish(self, before: &ChartSpec) {
        if self.spec != *before {
            let edit = CompoundEdit::EditChart {
                compound: self.compound,
                spec: Box::new(self.spec),
            };
            self.edits.commands.push(EditorCommand::Compound(edit));
        }
    }

    fn table(&self) -> Option<&Table> {
        self.document.tables().get(self.spec.table?)
    }

    fn numbers(&mut self, ui: &mut Ui, chart: &Chart) {
        let (config, availability) = (self.config, self.availability);
        section_header(ui, config, "Chart", None, availability);
        let kinds = ChartKind::ALL.map(|kind| (kind, kind.label()));
        if let Some(kind) = self.choice(ui, "Kind", &kinds, self.spec.kind) {
            let frame = self.document.settings().material_frame();
            self.spec = self.spec.clone().turned_into(kind, frame);
        }
        self.table_rows(ui);
        self.notes(ui, chart);
        if self.spec.kind != ChartKind::Line {
            let orders = [
                (ChartOrder::AsInTable, "As in table"),
                (ChartOrder::LargestFirst, "Largest first"),
                (ChartOrder::SmallestFirst, "Smallest first"),
            ];
            if let Some(order) = self.choice(ui, "Order", &orders, self.spec.order) {
                self.spec.order = order;
            }
        }
        let labels = [
            (ChartLabels::Values, "Numbers"),
            (ChartLabels::Shares, "Shares, %"),
            (ChartLabels::Nothing, "None"),
        ];
        if let Some(labels) = self.choice(ui, "Labels", &labels, self.spec.labels) {
            self.spec.labels = labels;
        }
        if self.spec.labels == ChartLabels::Values {
            self.format_row(ui);
            self.ends_row(ui);
        }
    }

    /// Выбор из списка слов. `None` — остались при своём.
    fn choice<T: Copy + PartialEq>(
        &self,
        ui: &mut Ui,
        label: &str,
        choices: &[(T, &str)],
        current: T,
    ) -> Option<T> {
        let shown = choices.iter().find(|(value, _)| *value == current);
        let shown = shown.map_or("", |(_, name)| name);
        let mut chosen = None;
        combo_row(ui, self.config, label, shown, self.availability, |menu| {
            for (value, name) in choices {
                if menu_marked_row(menu, name, *value == current, self.config).clicked() {
                    chosen = Some(*value).filter(|value| *value != current);
                }
            }
        });
        chosen
    }

    fn table_rows(&mut self, ui: &mut Ui) {
        let (config, availability) = (self.config, self.availability);
        let shown = self
            .table()
            .map_or("Choose a table", Table::name)
            .to_owned();
        let mut chosen = None;
        let mut opens = false;
        combo_row(ui, config, "Table", &shown, availability, |menu| {
            for table in self.document.tables().iter() {
                let is_current = self.spec.table == Some(table.id());
                if menu_marked_row(menu, table.name(), is_current, config).clicked() {
                    chosen = Some(table);
                }
            }
            if self.table().is_some() {
                menu_separator(menu, config);
                opens = menu_marked_row(menu, "Open the table", false, config).clicked();
            }
        });
        if let Some(table) = chosen.filter(|table| self.spec.table != Some(table.id())) {
            // Колонки другой таблицы с теми же именами остаются выбранными: чаще всего это она же, но новая.
            let has = |name: &str| table.sheet().column(name).is_some();
            if has(&self.spec.names) && has(&self.spec.values) {
                self.spec.table = Some(table.id());
            } else {
                self.spec = self.spec.clone().reading(table);
            }
        }
        if opens {
            self.edits.request = Some(EditorActionRequest::OpenChartTable);
        }
        let Some(table) = self.table() else {
            return;
        };
        let columns = table.sheet().columns().to_vec();
        let mut row = |label: &str, shown: &mut String| {
            let mut chosen = None;
            combo_row(ui, config, label, shown, availability, |menu| {
                for column in &columns {
                    if menu_marked_row(menu, column, column == shown, config).clicked() {
                        chosen = Some(column.clone());
                    }
                }
            });
            if let Some(chosen) = chosen {
                *shown = chosen;
            }
        };
        row("Names", &mut self.spec.names);
        row("Values", &mut self.spec.values);
    }

    /// Чего диаграмма не смогла взять из таблицы.
    fn notes(&self, ui: &mut Ui, chart: &Chart) {
        let warn = |ui: &mut Ui, text: String| {
            ui.colored_label(self.config.theme.conflict, text);
        };
        let Some(table) = self.table() else {
            let text = "The table was removed. The chart keeps its last numbers";
            return warn(ui, text.to_owned());
        };
        if table.sheet().column(&chart.spec.values).is_none() {
            let text = format!(
                "There is no column “{}” in this table now",
                chart.spec.values
            );
            return warn(ui, text);
        }
        let spoiled = spoiled_rows(&chart.spec, table);
        if spoiled.is_empty() {
            return;
        }
        let named = spoiled.iter().take(NAMED_ROWS);
        // Строки таблицы подписаны с единицы.
        let named: Vec<_> = named.map(|row| (row + 1).to_string()).collect();
        let rest = spoiled.len().saturating_sub(NAMED_ROWS);
        let rest = if rest > 0 {
            format!(" and {rest} more")
        } else {
            String::new()
        };
        let rows = if spoiled.len() == 1 { "Row" } else { "Rows" };
        let text = format!("{rows} {}{rest}: not a number, skipped", named.join(", "));
        warn(ui, text);
    }

    fn format_row(&mut self, ui: &mut Ui) {
        let plain = |format: &NumberFormat| NumberFormat {
            before: String::new(),
            after: String::new(),
            ..format.clone()
        };
        let current = plain(&self.spec.number);
        let (config, availability) = (self.config, self.availability);
        let shown = current.show(SAMPLE_NUMBER);
        let mut chosen = None;
        combo_row(ui, config, "Number", &shown, availability, |menu| {
            for format in formats(&current) {
                let label = format.show(SAMPLE_NUMBER);
                if menu_marked_row(menu, &label, format == current, config).clicked() {
                    chosen = Some(format);
                }
            }
            menu_separator(menu, config);
            let choices = [
                (Decimals::AsNeeded, "Decimals: as in the table"),
                (Decimals::Exactly(0), "No decimals"),
                (Decimals::Exactly(1), "One decimal"),
                (Decimals::Exactly(2), "Two decimals"),
            ];
            for (decimals, label) in choices {
                let is_current = current.decimals == decimals;
                if menu_marked_row(menu, label, is_current, config).clicked() {
                    chosen = Some(NumberFormat {
                        decimals,
                        ..current.clone()
                    });
                }
            }
        });
        if let Some(format) = chosen {
            let known = &mut self.spec.number;
            *known = NumberFormat {
                before: std::mem::take(&mut known.before),
                after: std::mem::take(&mut known.after),
                ..format
            };
        }
    }

    /// Слова до и после числа. Набор виден на картинке сразу и отменяется одним шагом.
    fn ends_row(&mut self, ui: &mut Ui) {
        let config = self.config;
        let number = &mut self.spec.number;
        let is_enabled = self.availability.is_enabled();
        let drag = &mut self.edits.drag;
        ui.horizontal(|row| {
            label_column(row, "Around it", config);
            let spacing = row.spacing().item_spacing.x;
            let width = ((row.available_width() - RIGHT_MARGIN - spacing) / 2.0).max(0.0);
            let fields = [("Before", &mut number.before), ("After", &mut number.after)];
            for (label, text) in fields {
                let field = TextEdit::singleline(text)
                    .hint_text(label)
                    .desired_width(width)
                    .min_size(egui::vec2(width, ROW_HEIGHT))
                    .vertical_align(Align::Center);
                let field = row.add_enabled(is_enabled, field);
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, is_enabled, label)
                });
                drag.typing_finished |= field.lost_focus();
            }
        });
    }

    fn number(
        &mut self,
        ui: &mut Ui,
        (label, id_salt): (&str, &'static str),
        (slider, limits): (RangeInclusive<f32>, RangeInclusive<f32>),
        value: f32,
    ) -> Option<f32> {
        let is_time = limits == GROW_LIMITS || limits == STEP_LIMITS;
        let spec = NumberRowSpec {
            label,
            id_salt,
            range: slider,
            typed: TypedRange::Wider(limits),
            suffix: if is_time { "s" } else { "px" },
            decimals: if is_time { 2 } else { 0 },
            step: if is_time { 0.05 } else { 1.0 },
            scale: SliderScale::Linear,
            home: Home::Absent,
        };
        let value = PropertyValue::Single(value);
        let drag = &mut self.edits.drag;
        number_row(ui, self.config, spec, value, self.availability, drag).value
    }

    fn look(&mut self, ui: &mut Ui) {
        section_header(ui, self.config, "Size", None, self.availability);
        let has_bars = matches!(self.spec.kind, ChartKind::Bars | ChartKind::Columns);
        if has_bars {
            let ranges = (THICKNESS_SLIDER, SIZE_LIMITS);
            let known = self.spec.thickness;
            let entered = self.number(ui, ("Thickness", "chart-thickness"), ranges, known);
            self.spec.thickness = entered.unwrap_or(known);
            let known = self.spec.gap;
            let entered = self.number(ui, ("Gap", "chart-gap"), (GAP_SLIDER, GAP_LIMITS), known);
            self.spec.gap = entered.unwrap_or(known);
        }
        let known = self.spec.text_size;
        let entered = self.number(
            ui,
            ("Text", "chart-text"),
            (TEXT_SLIDER, TEXT_LIMITS),
            known,
        );
        self.spec.text_size = entered.unwrap_or(known);
        let known = self.spec.width;
        let entered = self.number(
            ui,
            ("Width", "chart-width"),
            (SIZE_SLIDER, SIZE_LIMITS),
            known,
        );
        self.spec.width = entered.unwrap_or(known);
        let known = self.spec.height;
        let entered = self.number(
            ui,
            ("Height", "chart-height"),
            (SIZE_SLIDER, SIZE_LIMITS),
            known,
        );
        self.spec.height = entered.unwrap_or(known);
        if details_open(ui, "chart", self.config) {
            self.rare(ui);
        }
    }

    fn rare(&mut self, ui: &mut Ui) {
        let spec = NumberRowSpec {
            label: "Rows, at most",
            id_salt: "chart-most",
            range: 1.0..=30.0,
            typed: TypedRange::Wider(1.0..=MOST_PARTS as f32),
            suffix: "",
            decimals: 0,
            step: 1.0,
            scale: SliderScale::Linear,
            home: Home::Absent,
        };
        let value = PropertyValue::Single(self.spec.most as f32);
        let drag = &mut self.edits.drag;
        let entered = number_row(ui, self.config, spec, value, self.availability, drag).value;
        if let Some(most) = entered {
            self.spec.most = most.round().max(1.0) as usize;
        }
        if self.spec.kind == ChartKind::Line {
            let choices = [(false, "Its numbers"), (true, "Zero")];
            let current = Some(self.spec.from_zero);
            let availability = self.availability;
            let label = "Starts from";
            let chosen = choice_row(ui, self.config, availability, label, &choices, current);
            self.spec.from_zero = chosen.unwrap_or(self.spec.from_zero);
        }
    }

    fn growth(&mut self, ui: &mut Ui) {
        let is_on = self.spec.growth.is_some();
        if switch_header(ui, self.config, "Grow", is_on, self.availability) {
            self.spec.growth = (!is_on).then_some(USUAL_GROWTH);
            return;
        }
        let Some(growth) = self.spec.growth else {
            return;
        };
        let seconds = |time: Time| time.as_secs_f64() as f32;
        let ticks = |seconds: f32| {
            Time::from_ticks((f64::from(seconds) * TICKS_PER_SECOND as f64).round() as i64)
        };
        let known = seconds(growth.length);
        let entered = self.number(
            ui,
            ("Each", "chart-grow"),
            (GROW_SLIDER, GROW_LIMITS),
            known,
        );
        let length = entered.map_or(growth.length, ticks);
        let has_turns = matches!(self.spec.kind, ChartKind::Bars | ChartKind::Columns);
        let entered = has_turns.then(|| {
            let known = seconds(growth.step);
            self.number(
                ui,
                ("Next after", "chart-step"),
                (STEP_SLIDER, STEP_LIMITS),
                known,
            )
        });
        let step = entered.flatten().map_or(growth.step, ticks);
        self.spec.growth = Some(Growth { length, step });
    }
}

/// Привычные записи одного числа. Знаков после запятой столько же, сколько сейчас.
fn formats(current: &NumberFormat) -> Vec<NumberFormat> {
    let of = |grouping, mark, short: Option<ShortNames>| NumberFormat {
        grouping,
        mark,
        short,
        decimals: current.decimals,
        ..NumberFormat::default()
    };
    let (dot, comma) = (DecimalMark::Dot, DecimalMark::Comma);
    vec![
        of(Grouping::SPACE, dot, None),
        of(Grouping::SPACE, comma, None),
        of(Grouping::By(','), dot, None),
        of(Grouping::By('.'), comma, None),
        of(Grouping::Nothing, dot, None),
        of(Grouping::SPACE, dot, Some(ShortNames::latin())),
        of(Grouping::SPACE, comma, Some(ShortNames::latin())),
    ]
}
