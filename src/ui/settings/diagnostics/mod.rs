//! Страница «Diagnostics»: что редактор помнит о себе и что за это время пошло не так.

mod report;
pub(crate) mod words;

pub use report::ReportView;

use super::{
    SettingsAction, SettingsView,
    rows::{hint, row, switch, wide},
};
use crate::preferences::touched::Touched;
use crate::{
    black_box::{Broken, FragmentId, Incident, IncidentState, Status},
    config::AppConfig,
    theme::{fonts, shape::CONTROL_RADIUS},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        segmented::segmented,
    },
    workspace::{BlackBoxSettings, Detail, WorkspaceAction},
};
use egui::{Align, Layout, Margin, Sense, Ui, Vec2};
use recorder::{Choice, ItemId};
use std::{path::PathBuf, time::Duration};

const SEGMENTS_WIDTH: f32 = 350.0;
const CARD_PADDING: i8 = 10;
const DOT: f32 = 8.0;

/// Что страница знает о чёрном ящике в этом кадре.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticsView {
    pub broken: Option<Broken>,
    pub status: Option<Status>,
    pub incidents: Vec<Incident>,
    pub report: ReportView,
    pub waits_for_restart: bool,
    pub was_corrected: bool,
    /// Куда пишется или писалось бы на диск.
    pub folder: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiagnosticsAction {
    KeepLast,
    Forget(FragmentId),
    /// Собрать состав отчёта: на диск это ничего не пишет.
    PrepareReport(FragmentId),
    ChoosePiece(ItemId, Choice),
    /// Состав выбран: осталось назвать место.
    ChooseReportPlace,
    DropReport,
    ChooseFolder,
    ShowFolder(PathBuf),
}

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &SettingsView<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let Some(diagnostics) = view.diagnostics else {
        return;
    };
    let settings = &view.settings.black_box;
    let mut wanted = settings.clone();
    let mut asked = Vec::new();
    // Полоса прокрутки окна лежит поверх содержимого: правые кнопки от неё отодвинуты.
    let gutter = ui.spacing().scroll.bar_width + ui.spacing().item_spacing.x;
    let margin = Margin {
        right: gutter.ceil() as i8,
        ..Margin::ZERO
    };
    egui::Frame::new().inner_margin(margin).show(ui, |ui| {
        ui.colored_label(config.theme.text_secondary, words::ABOUT);
        ui.add_space(8.0);
        if let Some(reason) = &diagnostics.broken {
            ui.colored_label(config.theme.accent, words::broken(reason));
            ui.add_space(8.0);
        }
        memory_rows(ui, config, diagnostics, &mut wanted);
        disk_rows(ui, config, diagnostics, &mut wanted, &mut asked);
        if let Some(status) = &diagnostics.status {
            for note in words::notes(
                status,
                diagnostics.waits_for_restart,
                diagnostics.was_corrected,
            ) {
                ui.colored_label(config.theme.text_secondary, note);
            }
        }
        ui.add_space(8.0);
        trouble_list(ui, config, settings, diagnostics, &mut asked);
    });
    if let Some(touched) = Touched::between(settings.clone(), wanted) {
        // Настройка идёт тем же входом, что и остальные настройки окна.
        let change = WorkspaceAction::SetBlackBox(Box::new(touched));
        actions.push(SettingsAction::Workspace(change));
    }
    actions.extend(asked.into_iter().map(SettingsAction::Diagnostics));
}

fn memory_rows(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
) {
    if switch(ui, config, "Remember what happened", wanted.memory.enabled) {
        wanted.memory.enabled = !wanted.memory.enabled;
    }
    let remembers = match &view.status {
        Some(status) if wanted.memory.enabled => words::memory(status),
        _ => "Nothing is kept in memory.".to_owned(),
    };
    hint(ui, config, &remembers);
    if !wanted.memory.enabled && !wanted.disk.enabled {
        return;
    }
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
    // Ручка ставит один уровень всему: уровни подсистем из файла живут, пока её не тронули.
    if detail != wanted.detail() {
        wanted.set_detail(detail);
    }
    hint(
        ui,
        config,
        "Timings name the cause more often and cost a little more.",
    );
}

fn disk_rows(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    if switch(ui, config, "Keep on disk too", wanted.disk.enabled) {
        wanted.disk.enabled = !wanted.disk.enabled;
    }
    let promise = words::disk_promise(wanted.disk_quota_mb(), wanted.keep_days());
    hint(ui, config, &promise);
    if !wanted.disk.enabled {
        return;
    }
    row(ui, config, "Use up to", |knob| {
        let limits = BlackBoxSettings::DISK_LIMITS_MB;
        let spec = NumberSpec::new("settings_diagnostics_quota", "Use up to")
            .range(f64::from(*limits.start())..=f64::from(*limits.end()))
            .suffix(" MB")
            .width(96.0);
        let value = NumberValue::Single(f64::from(wanted.disk_quota_mb()));
        let field = NumberField::new(spec, value, config);
        if let NumberEdit::Changed(quota) = field.show(knob, Availability::enabled()).edit {
            wanted.set_disk_quota_mb(quota as u32);
        }
    });
    let mut days = wanted.keep_days();
    row(ui, config, "Keep for", |knob| {
        wide(knob, SEGMENTS_WIDTH, |knob| {
            let choices = [
                (Some(1), "1 day"),
                (Some(7), "7 days"),
                (Some(14), "14 days"),
                (Some(30), "30 days"),
                (None, "Always"),
            ];
            segmented(knob, &choices, &mut days, config);
        });
    });
    wanted.set_keep_days(days);
    row(ui, config, "Folder", |knob| {
        let mut button = |label: &str| {
            let ready = Availability::enabled();
            labelled_button(knob, None, label, ButtonLook::Raised, ready, config).clicked()
        };
        if let Some(folder) = &view.folder
            && button("Show folder")
        {
            asked.push(DiagnosticsAction::ShowFolder(folder.clone()));
        }
        if button("Change folder…") {
            asked.push(DiagnosticsAction::ChooseFolder);
        }
        if wanted.disk.folder.is_some() && button("Use the usual folder") {
            wanted.disk.folder = None;
        }
    });
    let mut text = view
        .folder
        .as_ref()
        .map_or_else(String::new, |folder| format!("{}\n", folder.display()));
    if let Some(status) = &view.status {
        text.push_str(&words::disk_state(status));
    }
    hint(ui, config, &text);
}

fn trouble_list(
    ui: &mut Ui,
    config: &AppConfig,
    settings: &BlackBoxSettings,
    view: &DiagnosticsView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    ui.horizontal(|line| {
        line.label(fonts::strong("What went wrong", 14.0, theme.text_primary));
        line.with_layout(Layout::right_to_left(Align::Center), |end| {
            let is_recording = view.status.as_ref().is_some_and(Status::is_recording);
            let availability = if is_recording {
                Availability::enabled()
            } else {
                Availability::disabled("Nothing is being recorded")
            };
            let label = keep_last_label(kept_by_button(settings, view.status.as_ref()));
            let look = ButtonLook::Raised;
            if labelled_button(end, None, &label, look, availability, config).clicked() {
                asked.push(DiagnosticsAction::KeepLast);
            }
        });
    });
    ui.add_space(4.0);
    if view.incidents.is_empty() {
        ui.colored_label(theme.text_secondary, words::NOTHING_WRONG);
        return;
    }
    for incident in &view.incidents {
        // Кнопки одинаковы у всех строк: без номера строки egui спутал бы их.
        ui.push_id(incident.id.0, |ui| {
            card(ui, config, incident, &view.report, asked);
            if view.report.is_about(incident.id) {
                report::show(ui, config, &view.report, asked);
            }
        });
        ui.add_space(4.0);
    }
}

/// Сколько на самом деле заберёт кнопка: не больше, чем помнит память. Меньше секунды недостачи — это шаг записей,
/// а не потеря.
fn kept_by_button(settings: &BlackBoxSettings, status: Option<&Status>) -> Duration {
    let remembered = status.and_then(|status| status.memory.remembers_ms);
    match remembered {
        Some(milliseconds) => shortened(settings, Duration::from_millis(milliseconds)),
        None => settings.keep_last(),
    }
}

fn shortened(settings: &BlackBoxSettings, remembered: Duration) -> Duration {
    let asked = settings.keep_last();
    if remembered + Duration::from_secs(1) < asked {
        remembered
    } else {
        asked
    }
}

fn keep_last_label(length: Duration) -> String {
    let seconds = length.as_secs();
    match seconds {
        60 => "Keep the last minute".to_owned(),
        _ if seconds >= 60 && seconds.is_multiple_of(60) => {
            format!("Keep the last {} minutes", seconds / 60)
        }
        _ => format!("Keep the last {seconds} seconds"),
    }
}

fn card(
    ui: &mut Ui,
    config: &AppConfig,
    incident: &Incident,
    report: &ReportView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    let frame = egui::Frame::new()
        .fill(theme.card_bg)
        .stroke(egui::Stroke::new(1.0, theme.panel_edge))
        .corner_radius(CONTROL_RADIUS)
        .inner_margin(CARD_PADDING);
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|line| {
            let (dot, _) = line.allocate_exact_size(Vec2::splat(DOT), Sense::hover());
            line.painter()
                .circle_filled(dot.center(), DOT / 2.0, theme.accent);
            line.with_layout(Layout::right_to_left(Align::Center), |end| {
                card_buttons(end, config, incident, report, asked);
                // Всё оставшееся место — словам: они переносятся, а не уезжают под кнопки.
                end.with_layout(Layout::top_down(Align::Min), |text| {
                    text.colored_label(theme.text_primary, words::title(incident.happening));
                    text.colored_label(theme.text_secondary, words::details(incident));
                });
            });
        });
    });
}

fn card_buttons(
    ui: &mut Ui,
    config: &AppConfig,
    incident: &Incident,
    report: &ReportView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let look = ButtonLook::Raised;
    let ready = Availability::enabled();
    if labelled_button(ui, None, "Forget", look, ready, config).clicked() {
        asked.push(DiagnosticsAction::Forget(incident.id));
    }
    let availability = match incident.state {
        _ if report.is_busy() => Availability::disabled("Another report is being made"),
        _ if report.is_about(incident.id) => {
            Availability::disabled("Choose below what goes into it")
        }
        IncidentState::Ready => Availability::enabled(),
        IncidentState::StillRecording => Availability::disabled("Still recording"),
        IncidentState::OnDiskOnly => Availability::disabled("Turn on remembering to make reports"),
    };
    let look = ButtonLook::Raised;
    if labelled_button(ui, None, "Save report…", look, availability, config).clicked() {
        asked.push(DiagnosticsAction::PrepareReport(incident.id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_promises_no_more_than_the_memory_holds() {
        let settings = BlackBoxSettings::default();
        let label = |remembered| {
            let length = match remembered {
                Some(length) => shortened(&settings, length),
                None => kept_by_button(&settings, None),
            };
            keep_last_label(length)
        };
        assert_eq!(label(None), "Keep the last minute");
        assert_eq!(
            label(Some(Duration::from_secs(7))),
            "Keep the last 7 seconds"
        );
        assert_eq!(
            label(Some(Duration::from_millis(59_500))),
            "Keep the last minute"
        );
    }
}
