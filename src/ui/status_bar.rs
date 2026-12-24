//! Тонкая служебная полоса внизу окна: параметры проекта и последний отклик команды.

use egui::{Align, Layout, RichText, Ui};

use crate::config::AppConfig;
use crate::model::project::Project;
use crate::state::UiState;

const TEXT_SIZE: f32 = 11.0;
/// Подписи стоят на одной линии с содержимым панелей над ними.
const SIDE_INSET: f32 = 18.0;
const GROUP_GAP: f32 = 16.0;

pub fn show(ui: &mut Ui, state: &UiState, config: &AppConfig, project: &Project) {
    let quiet = |text: String| {
        RichText::new(text)
            .size(TEXT_SIZE)
            .color(config.theme.text_secondary)
    };
    ui.with_layout(Layout::left_to_right(Align::Center), |row| {
        row.spacing_mut().item_spacing.x = GROUP_GAP;
        row.add_space(SIDE_INSET);
        row.label(quiet(project.settings().label()));
        row.label(quiet(format!("Tracks: {}", project.tracks().len())));
        row.label(quiet(format!("Clips: {}", project.clip_count())));
        if state.dropped_frames > 0 {
            row.label(quiet(format!("Dropped frames: {}", state.dropped_frames)))
                .on_hover_text(
                    "How many frames the last playback skipped because they were not ready in time",
                );
        }
        // Сообщение живёт несколько секунд и должно быть заметно, пока оно есть.
        if let Some(notice) = &state.last_notice {
            row.label(
                RichText::new(notice)
                    .size(TEXT_SIZE)
                    .color(config.theme.text_primary),
            );
        }
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(SIDE_INSET);
            right.label(quiet("Fasticut 0.1".to_owned()));
        });
    });
}
