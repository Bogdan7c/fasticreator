//! Страница «Diagnostics»: что редактор помнит о себе и что за это время пошло не так.

mod earlier;
mod journey;
mod problems;
mod recording;
mod report;
mod still;
pub(crate) mod words;

pub use report::ReportView;

use super::{
    SettingsAction, SettingsView,
    rows::{hint, switch},
};
use crate::preferences::touched::Touched;
use crate::widgets::deed::LeadsTo as _;
use crate::{
    black_box::{Broken, CaptureStatus, FragmentId, Incident, IncidentState, Opened, Status},
    config::AppConfig,
    theme::{fonts, shape::CONTROL_RADIUS},
    ui::anchor::note_heading,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
    workspace::{BlackBoxSettings, WorkspaceAction},
};
use egui::{Align, Layout, Margin, Sense, Ui, Vec2};
use recorder::{Choice, ItemId};
use std::{path::PathBuf, time::Duration};

const SEGMENTS_WIDTH: f32 = 350.0;
const CARD_PADDING: i8 = 10;
const DOT: f32 = 8.0;
const WENT_WRONG: &str = "What went wrong";

/// Что страница знает о чёрном ящике в этом кадре.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticsView {
    pub broken: Option<Broken>,
    pub status: Option<Status>,
    pub incidents: Vec<Incident>,
    /// Раскрытое происшествие.
    pub opened: Option<(FragmentId, Opened)>,
    pub captures: CaptureStatus,
    pub report: ReportView,
    pub waits_for_restart: bool,
    pub was_corrected: bool,
    /// Куда пишется или писалось бы на диск.
    pub folder: Option<PathBuf>,
}

impl DiagnosticsView {
    fn is_recording(&self) -> bool {
        self.status.as_ref().is_some_and(Status::is_recording)
    }

    fn opened(&self, incident: FragmentId) -> Option<&Opened> {
        let (id, opened) = self.opened.as_ref()?;
        (*id == incident).then_some(opened)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum DiagnosticsAction {
    KeepLast,
    Forget(FragmentId),
    /// Отпустить момент, сбережённый в прошлый запуск: имя его закрепления на диске.
    ForgetEarlier(String),
    /// Раскрыть происшествие: что из чего выросло.
    Open(FragmentId),
    Close,
    /// Снять кадр на экране изнутри, один раз.
    CaptureNow,
    /// Стереть прошлые файлы журнала.
    ClearDisk,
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
    let Some(fresh) = view.diagnostics else {
        return;
    };
    let diagnostics = &*still::view_to_show(ui.ctx(), fresh);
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
        // Каждая часть — в своём ящике. Безымянные ручки egui узнаёт по счёту, а карточек бывает разное число: без ящиков ручка ниже
        // становилась бы другой, и клавиши, которыми до неё дошли, доставались бы никому.
        ui.push_id("now", |ui| {
            recording_now(ui, config, diagnostics, &mut wanted);
        });
        ui.add_space(8.0);
        ui.push_id("troubles", |ui| {
            trouble_list(ui, config, diagnostics, &mut wanted, &mut asked);
        });
        ui.add_space(8.0);
        ui.push_id("settings", |ui| {
            recording::show(ui, config, diagnostics, &mut wanted, &mut asked);
        });
    });
    if let Some(touched) = Touched::between(settings.clone(), wanted) {
        // Настройка идёт тем же входом, что и остальные настройки окна.
        let change = WorkspaceAction::SetBlackBox(Box::new(touched));
        actions.push(SettingsAction::Workspace(change));
    }
    actions.extend(asked.into_iter().map(SettingsAction::Diagnostics));
}

/// Что пишется сейчас, куда и чего это стоит.
fn recording_now(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
) {
    ui.colored_label(config.theme.text_secondary, words::ABOUT);
    ui.add_space(8.0);
    if let Some(reason) = &view.broken {
        ui.colored_label(config.theme.accent, words::broken(reason));
        ui.add_space(8.0);
    }
    memory_rows(ui, config, view, wanted);
    disk_rows(ui, config, view, wanted);
    if let Some(status) = &view.status {
        ui.colored_label(config.theme.text_secondary, words::cost(status));
        for note in words::notes(status, view.waits_for_restart, view.was_corrected) {
            ui.colored_label(config.theme.text_secondary, note);
        }
    }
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
    if wanted.memory.enabled && !wanted.disk.enabled {
        hint(ui, config, words::MEMORY_ONLY);
    }
}

/// Диск на первом взгляде — один тумблер: папка, место и срок лежат в «Recording settings».
fn disk_rows(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
) {
    if switch(ui, config, "Keep on disk too", wanted.disk.enabled) {
        wanted.disk.enabled = !wanted.disk.enabled;
    }
    let mut text = words::disk_promise(wanted.disk_quota_mb(), wanted.keep_days());
    if let Some(status) = view.status.as_ref().filter(|_| wanted.disk.enabled) {
        text = format!("{text}\n{}", words::disk_state(status));
    }
    hint(ui, config, &text);
}

fn trouble_list(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    wanted: &mut BlackBoxSettings,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    note_heading(ui.ctx(), WENT_WRONG, ui.cursor().top());
    ui.horizontal(|line| {
        line.label(fonts::strong(WENT_WRONG, 14.0, theme.text_primary));
        line.with_layout(Layout::right_to_left(Align::Center), |end| {
            let availability = if view.is_recording() {
                Availability::enabled()
            } else {
                Availability::disabled("Nothing is being recorded")
            };
            let label = keep_last_label(kept_by_button(wanted, view.status.as_ref()));
            let look = ButtonLook::Raised;
            if labelled_button(end, None, &label, look, availability, config)
                .stays_here()
                .clicked()
            {
                asked.push(DiagnosticsAction::KeepLast);
            }
        });
    });
    ui.add_space(4.0);
    if view.incidents.is_empty() {
        ui.colored_label(theme.text_secondary, words::NOTHING_WRONG);
        ui.add_space(4.0);
    }
    for incident in &view.incidents {
        let name = format!("incident {}", incident.id.0);
        note_heading(ui.ctx(), &name, ui.cursor().top());
        // Кнопки одинаковы у всех строк: без номера строки egui спутал бы их.
        ui.push_id(incident.id.0, |ui| {
            card(ui, config, incident, view, asked);
            if let Some(opened) = view.opened(incident.id) {
                journey::show(ui, config, (incident, opened), wanted);
            }
            if view.report.is_about(incident.id) {
                report::show(ui, config, &view.report, asked);
            }
        });
        ui.add_space(4.0);
    }
    earlier::show(ui, config, view, asked);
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
    view: &DiagnosticsView,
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
                card_buttons(end, config, incident, view, asked);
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
    view: &DiagnosticsView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let report = &view.report;
    let look = ButtonLook::Raised;
    let ready = Availability::enabled();
    if labelled_button(ui, None, "Forget", look, ready, config)
        .stays_here()
        .clicked()
    {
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
    if labelled_button(ui, None, "Save report…", look, availability, config)
        .leads_to(&["diagnostics.save_report"])
        .clicked()
    {
        asked.push(DiagnosticsAction::PrepareReport(incident.id));
    }
    let is_open = view.opened(incident.id).is_some();
    let (label, action) = if is_open {
        ("Hide details", DiagnosticsAction::Close)
    } else {
        ("Show details", DiagnosticsAction::Open(incident.id))
    };
    let availability = match incident.state {
        IncidentState::Ready => Availability::enabled(),
        IncidentState::StillRecording => Availability::disabled("Still recording"),
        IncidentState::OnDiskOnly => Availability::disabled("Turn on remembering to see them"),
    };
    let look = ButtonLook::Raised;
    if labelled_button(ui, None, label, look, availability, config)
        .stays_here()
        .clicked()
    {
        asked.push(action);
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
