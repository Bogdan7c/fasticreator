//! Тонкая служебная полоса внизу окна: параметры проекта и последний отклик команды.

use egui::{Align, CursorIcon, Label, Layout, RichText, Sense, Ui};

use crate::config::AppConfig;
use crate::model::project::Project;
use crate::state::{UiState, proxies::ProxyProgress};

const TEXT_SIZE: f32 = 11.0;
/// Подписи стоят на одной линии с содержимым панелей над ними.
const SIDE_INSET: f32 = 18.0;
const GROUP_GAP: f32 = 16.0;

/// Куда ведёт щелчок по полосе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusBarRequest {
    /// По размеру кадра: человек хочет его сменить.
    ProjectSettings,
    /// По знаку глубокой записи: где её убавить.
    Diagnostics,
}

/// Рисует полосу и отвечает, куда по ней щёлкнули.
pub fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    project: &Project,
) -> Option<StatusBarRequest> {
    let mut asked = None;
    let quiet = |text: String| {
        RichText::new(text)
            .size(TEXT_SIZE)
            .color(config.theme.text_secondary)
    };
    ui.with_layout(Layout::left_to_right(Align::Center), |row| {
        row.spacing_mut().item_spacing.x = GROUP_GAP;
        row.add_space(SIDE_INSET);
        let format = Label::new(quiet(project.settings().label())).sense(Sense::click());
        let format = row.add(format).on_hover_cursor(CursorIcon::PointingHand);
        if format.on_hover_text("Project settings").clicked() {
            asked = Some(StatusBarRequest::ProjectSettings);
        }
        row.label(quiet(format!("Tracks: {}", project.tracks().len())));
        row.label(quiet(format!("Clips: {}", project.clip_count())));
        if state.dropped_frames > 0 {
            row.label(quiet(format!("Dropped frames: {}", state.dropped_frames)))
                .on_hover_text(
                    "How many frames the last playback skipped because they were not ready in time",
                );
        }
        if state.proxies.is_rough {
            row.label(quiet("Light preview".to_owned())).on_hover_text(
                "The player shows proxies or half-size frames. Export always uses the originals",
            );
        }
        if let Some(progress) = state.proxies.progress {
            let ProxyProgress { ready, whole } = progress;
            row.label(quiet(format!("Proxies: {ready} of {whole}")))
                .on_hover_text("Light copies of heavy files are made while you are not editing");
        }
        if state.is_recording_deeply {
            let sign = RichText::new("Deep recording").size(TEXT_SIZE);
            let sign = Label::new(sign.color(config.theme.accent)).sense(Sense::click());
            let sign = row.add(sign).on_hover_cursor(CursorIcon::PointingHand);
            let about =
                "The editor records every frame in detail. This makes it slower. Click to change";
            if sign.on_hover_text(about).clicked() {
                asked = Some(StatusBarRequest::Diagnostics);
            }
        }
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(SIDE_INSET);
            right.label(quiet("Fasticreator 0.1".to_owned()));
            // Сообщению — всё, что осталось между соседями.
            right.with_layout(Layout::left_to_right(Align::Center), |rest| {
                notice(rest, state, config);
            });
        });
    });
    asked
}

/// Сообщение живёт несколько секунд и должно быть заметно, пока оно есть. Длинное обрезано, а целиком — в подсказке, вместе с
/// подробностью.
fn notice(ui: &mut Ui, state: &UiState, config: &AppConfig) {
    let Some(text) = &state.last_notice else {
        return;
    };
    let shown = RichText::new(text)
        .size(TEXT_SIZE)
        .color(config.theme.text_primary);
    let shown = Label::new(shown).truncate().show_tooltip_when_elided(false);
    let label = ui.add(shown);
    match state.notice_detail() {
        Some(detail) => label.on_hover_text(format!("{text}\n{detail}")),
        None => label.on_hover_text(text),
    };
}
