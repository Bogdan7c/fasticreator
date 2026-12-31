//! «Recording settings»: сколько писать, куда и чем за это платить. Раздел раскрывают сами: для первого взгляда на страницу он не
//! нужен.
use super::{DiagnosticsAction, DiagnosticsView, SEGMENTS_WIDTH, problems, words};
use crate::{
    black_box::words::{level, subsystem},
    config::AppConfig,
    theme::fonts,
    ui::{
        anchor::note_heading,
        settings::rows::{hint, row, wide},
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{BlackBoxSettings, Detail},
};
use egui::{ComboBox, Grid, RichText, Ui, WidgetInfo, WidgetType};
use recorder::{Levels, bounds};
use std::{ops::RangeInclusive, time::Duration};
use trace::{Level, Subsystem};

const NUMBER_WIDTH: f32 = 96.0;
const LEVEL_WIDTH: f32 = 130.0;
const COLUMN_GAP: f32 = 16.0;
const EVERY_PART: &str = "Every part";
const SINKS: [&str; 2] = ["Memory", "Disk"];

/// В чём показывают то, что хранится мельче.
#[derive(Clone, Copy)]
pub(super) struct Unit {
    pub size: u64,
    pub suffix: &'static str,
}

impl Unit {
    /// Двоичный, как у умолчаний рекордера: иначе 512 МиБ читались бы как «536».
    pub const MEGABYTES: Self = Self::of(1 << 20, " MB");
    pub const KILOBYTES: Self = Self::of(1 << 10, " KB");
    pub const MILLISECONDS: Self = Self::of(1, " ms");
    pub const SECONDS: Self = Self::of(1000, " s");
    pub const MINUTES: Self = Self::of(60 * 1000, " min");
    pub const PIECES: Self = Self::of(1, "");

    const fn of(size: u64, suffix: &'static str) -> Self {
        Self { size, suffix }
    }
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    section(ui, config, "Recording settings", |ui| {
        detail_row(ui, config, wanted);
        section(ui, config, "Part by part", |ui| levels(ui, config, wanted));
        section(ui, config, "Memory", |ui| {
            memory_rows(ui, config, wanted);
        });
        section(ui, config, "Disk", |ui| {
            disk_rows(ui, config, view, wanted, asked);
        });
        section(ui, config, "Problems and kept moments", |ui| {
            problems::moments(ui, config, wanted);
        });
        section(ui, config, "Pictures and sound from the inside", |ui| {
            problems::captures(ui, config, view, wanted, asked);
        });
        section(ui, config, "Reports", |ui| report_rows(ui, config, wanted));
        if let Some(status) = &view.status
            && !status.unavailable.is_empty()
        {
            section(ui, config, "Not measured", |ui| {
                for line in status.unavailable.iter().map(words::unavailable) {
                    ui.colored_label(config.theme.text_secondary, line);
                }
            });
        }
        ui.add_space(6.0);
        reset(ui, config, wanted);
    });
}

/// Часть страницы, которую раскрывают щелчком.
fn section(ui: &mut Ui, config: &AppConfig, title: &str, content: impl FnOnce(&mut Ui)) {
    note_heading(ui.ctx(), title, ui.cursor().top());
    let title = RichText::new(title).color(config.theme.text_primary);
    ui.collapsing(title, content);
}

fn detail_row(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    let mut detail = wanted.detail();
    row(ui, config, "Details", |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            let choices = [
                (Detail::Events, "Events"),
                (Detail::Timings, "With timings"),
            ];
            segmented(knob, &choices, &mut detail, config);
        });
    });
    // Ручка ставит один уровень всему: уровни отдельных подсистем живут, пока её не тронули.
    if detail != wanted.detail() {
        wanted.set_detail(detail);
    }
    hint(
        ui,
        config,
        "Timings name the cause more often and cost a little more.",
    );
}

/// Уровень каждой подсистемы у каждого приёмника.
fn levels(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    ui.colored_label(config.theme.text_secondary, words::LEVELS);
    let theme = &config.theme;
    Grid::new("settings_diagnostics_levels")
        .num_columns(3)
        .spacing([COLUMN_GAP, 4.0])
        .show(ui, |grid| {
            for title in [""].into_iter().chain(SINKS) {
                grid.label(fonts::strong(title, 12.0, theme.text_secondary));
            }
            grid.end_row();
            let sinks = [&mut wanted.memory.levels, &mut wanted.disk.levels];
            grid.colored_label(theme.text_primary, EVERY_PART);
            for (sink, levels) in sinks.into_iter().enumerate() {
                let common = common_level(levels);
                let shown = common.map_or("Different", level);
                if let Some(chosen) = level_list(grid, (EVERY_PART, sink), shown, common) {
                    *levels = Levels::everywhere(chosen);
                }
            }
            grid.end_row();
            for part in Subsystem::ALL {
                grid.colored_label(theme.text_primary, subsystem(*part));
                let sinks = [&mut wanted.memory.levels, &mut wanted.disk.levels];
                for (sink, levels) in sinks.into_iter().enumerate() {
                    let now = levels.of(*part);
                    let id = (subsystem(*part), sink);
                    if let Some(chosen) = level_list(grid, id, level(now), Some(now)) {
                        levels.set(*part, chosen);
                    }
                }
                grid.end_row();
            }
        });
    ui.add_space(6.0);
}

/// Уровень, общий для всех подсистем. `None` — он у них разный.
fn common_level(levels: &Levels) -> Option<Level> {
    let first = levels.of(*Subsystem::ALL.first()?);
    let is_common = Subsystem::ALL.iter().all(|part| levels.of(*part) == first);
    is_common.then_some(first)
}

fn level_list(ui: &mut Ui, id: (&str, usize), shown: &str, now: Option<Level>) -> Option<Level> {
    let mut chosen = None;
    let list = ComboBox::from_id_salt(("settings_diagnostics_level", id))
        .selected_text(shown)
        .width(LEVEL_WIDTH)
        .show_ui(ui, |menu| {
            for choice in Level::ALL {
                let is_now = now == Some(*choice);
                if menu.selectable_label(is_now, level(*choice)).clicked() && !is_now {
                    chosen = Some(*choice);
                }
            }
        });
    // В таблице два десятка одинаковых списков: по одному выбранному их не различить ни программе чтения с экрана, ни проверке.
    let (part, sink) = id;
    let place = SINKS.get(sink).copied().unwrap_or_default();
    let name = format!("{part}, {place}: {shown}");
    let kind = WidgetType::ComboBox;
    list.response
        .widget_info(|| WidgetInfo::labeled(kind, true, &name));
    chosen
}

fn memory_rows(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    let memory = &mut wanted.memory;
    let size = Unit::MEGABYTES;
    row(ui, config, "For the latest records", |knob| {
        let limits = bounds::RINGS_BYTES;
        let label = "For the latest records";
        amount(knob, config, label, size, limits, &mut memory.rings_bytes);
    });
    hint(ui, config, words::RINGS);
    row(ui, config, "For kept moments", |knob| {
        let limits = bounds::PINNED_BYTES;
        let label = "For kept moments";
        amount(knob, config, label, size, limits, &mut memory.pinned_bytes);
    });
    row(ui, config, "One moment up to", |knob| {
        let limits = bounds::FRAGMENT_BYTES;
        let label = "One moment up to";
        amount(
            knob,
            config,
            label,
            size,
            limits,
            &mut memory.fragment_bytes,
        );
    });
    hint(ui, config, words::FRAGMENT);
}

fn disk_rows(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    folder_row(ui, config, view, wanted, asked);
    row(ui, config, "Use up to", |knob| {
        let limits = bounds::QUOTA_BYTES;
        let quota = &mut wanted.disk.quota_bytes;
        amount(knob, config, "Use up to", Unit::MEGABYTES, limits, quota);
    });
    let mut days = wanted.keep_days();
    choice(
        ui,
        config,
        "Keep for",
        &[
            (Some(1), "1 day"),
            (Some(7), "7 days"),
            (Some(14), "14 days"),
            (Some(30), "30 days"),
            (None, "Always"),
        ],
        &mut days,
    );
    wanted.set_keep_days(days);
    let disk = &mut wanted.disk;
    choice(
        ui,
        config,
        "Stop writing after",
        &[
            (None, "Never"),
            (Some(Duration::from_secs(10 * 60)), "10 min"),
            (Some(Duration::from_secs(60 * 60)), "1 hour"),
            (Some(Duration::from_secs(8 * 60 * 60)), "8 hours"),
        ],
        &mut disk.stop_after,
    );
    row(ui, config, "Start a new file every", |knob| {
        let limits = bounds::SEGMENT_BYTES;
        let label = "New file by size";
        let size = Unit::MEGABYTES;
        amount(knob, config, label, size, limits, &mut disk.segment_bytes);
        knob.colored_label(config.theme.text_secondary, "or");
        let limits = bounds::SEGMENT_LENGTH;
        let label = "New file by time";
        let unit = Unit::MINUTES;
        length(knob, config, label, unit, limits, &mut disk.segment_length);
    });
    hint(ui, config, words::ROTATION);
    row(ui, config, "Compression", |knob| {
        compression(knob, config, "Compression", &mut disk.compression);
    });
    hint(ui, config, words::COMPRESSION);
    if disk.enabled {
        row(ui, config, "Old records", |knob| {
            if raised(knob, config, "Delete old records") {
                asked.push(DiagnosticsAction::ClearDisk);
            }
        });
        hint(ui, config, words::CLEARING);
    }
}

fn folder_row(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    row(ui, config, "Folder", |knob| {
        if let Some(folder) = &view.folder
            && raised(knob, config, "Show folder")
        {
            asked.push(DiagnosticsAction::ShowFolder(folder.clone()));
        }
        if raised(knob, config, "Change folder…") {
            asked.push(DiagnosticsAction::ChooseFolder);
        }
        if wanted.disk.folder.is_some() && raised(knob, config, "Use the usual folder") {
            wanted.disk.folder = None;
        }
    });
    if let Some(folder) = &view.folder {
        hint(ui, config, &folder.display().to_string());
    }
}

fn report_rows(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    row(ui, config, "One report up to", |knob| {
        let limits = bounds::PACKAGE_BYTES;
        let own = &mut wanted.package.limit_bytes;
        let label = "One report up to";
        amount(knob, config, label, Unit::MEGABYTES, limits, own);
    });
    row(ui, config, "Report compression", |knob| {
        let own = &mut wanted.package.compression;
        compression(knob, config, "Report compression", own);
    });
    hint(ui, config, words::REPORT_CONTENTS);
}

fn reset(ui: &mut Ui, config: &AppConfig, wanted: &mut BlackBoxSettings) {
    let usual = BlackBoxSettings::default();
    let ready = if *wanted == usual {
        Availability::disabled("Everything here is as it came")
    } else {
        Availability::enabled()
    };
    let look = ButtonLook::Raised;
    let label = "Reset recording settings";
    if labelled_button(ui, None, label, look, ready, config).clicked() {
        *wanted = usual;
    }
    ui.colored_label(config.theme.text_secondary, words::RESET);
}

fn raised(ui: &mut Ui, config: &AppConfig, label: &str) -> bool {
    let ready = Availability::enabled();
    labelled_button(ui, None, label, ButtonLook::Raised, ready, config).clicked()
}

/// Строка с соседними сегментами. Значение не из списка — вписанное в файл — ни одного сегмента не отмечает и живёт, пока не
/// выбрали другое.
fn choice<Kind: Copy + PartialEq>(
    ui: &mut Ui,
    config: &AppConfig,
    label: &str,
    choices: &[(Kind, &str)],
    chosen: &mut Kind,
) {
    row(ui, config, label, |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            segmented(knob, choices, chosen, config);
        });
    });
}

fn compression(ui: &mut Ui, config: &AppConfig, label: &'static str, own: &mut u32) {
    let mut strength = u64::from(*own);
    let limits = bounds::COMPRESSION;
    amount(ui, config, label, Unit::PIECES, limits, &mut strength);
    *own = u32::try_from(strength).unwrap_or(*own);
}

/// Число в крупных единицах. Нетронутое не переписывается: в файле могло стоять некратное.
pub(super) fn amount(
    ui: &mut Ui,
    config: &AppConfig,
    label: &'static str,
    unit: Unit,
    limits: RangeInclusive<u64>,
    own: &mut u64,
) {
    let shown = |stored: u64| stored as f64 / unit.size as f64;
    // Предел мельче единицы показа поднимается до неё: ноль мегабайт рекордер всё равно не принял бы.
    let least = shown(*limits.start()).ceil();
    let spec = NumberSpec::new(label, label)
        .range(least..=shown(*limits.end()))
        .suffix(unit.suffix)
        .width(NUMBER_WIDTH);
    let value = NumberValue::Single(shown(*own));
    let field = NumberField::new(spec, value, config);
    if let NumberEdit::Changed(number) = field.show(ui, Availability::enabled()).edit {
        // За пределы число уже не выпустило само поле.
        *own = (number * unit.size as f64).round() as u64;
    }
}

/// То же для длительности: пределы и единица — в миллисекундах.
pub(super) fn length(
    ui: &mut Ui,
    config: &AppConfig,
    label: &'static str,
    unit: Unit,
    limits: RangeInclusive<u64>,
    own: &mut Duration,
) {
    let before = u64::try_from(own.as_millis()).unwrap_or(u64::MAX);
    let mut milliseconds = before;
    amount(ui, config, label, unit, limits, &mut milliseconds);
    if milliseconds != before {
        *own = Duration::from_millis(milliseconds);
    }
}

/// То же для счёта предметов.
pub(super) fn count(
    ui: &mut Ui,
    config: &AppConfig,
    label: &'static str,
    suffix: &'static str,
    limits: RangeInclusive<u64>,
    own: &mut u32,
) {
    let mut pieces = u64::from(*own);
    let unit = Unit { size: 1, suffix };
    amount(ui, config, label, unit, limits, &mut pieces);
    *own = u32::try_from(pieces).unwrap_or(*own);
}
