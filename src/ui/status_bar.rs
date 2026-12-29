//! Тонкая служебная полоса внизу окна: параметры проекта и последний отклик команды.

use egui::{Align, CursorIcon, Id, Label, Layout, RichText, Sense, Ui, UiBuilder};

use crate::config::AppConfig;
use crate::model::project::Project;
use crate::state::{UiState, pointing::NoteWish, proxies::ProxyProgress};
use crate::ui::program_notes;

const TEXT_SIZE: f32 = 11.0;
/// Подписи стоят на одной линии с содержимым панелей над ними.
const SIDE_INSET: f32 = 18.0;
const GROUP_GAP: f32 = 16.0;

/// О чём просит человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusWish {
    /// Щёлкнули по размеру кадра: его хотят сменить.
    ProjectSettings,
    /// Ответ на подпись чужой программы.
    Note(NoteWish),
}

/// Рисует полосу. `waits_for` — что человеку закончить, прежде чем смотреть, на что указала программа.
pub fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    project: &Project,
    waits_for: Option<&'static str>,
) -> Option<StatusWish> {
    let mut wish = None;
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
            wish = Some(StatusWish::ProjectSettings);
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
        // Сообщение живёт несколько секунд и должно быть заметно, пока оно есть.
        if let Some(notice) = &state.last_notice {
            let label = row.label(
                RichText::new(notice)
                    .size(TEXT_SIZE)
                    .color(config.theme.text_primary),
            );
            if let Some(detail) = state.notice_detail() {
                label.on_hover_text(detail);
            }
        }
        // Имя у этой части своё: слева надписи приходят и гаснут, и от их числа кнопка меняла бы имя, теряя начатый щелчок. А с новой
        // подсветкой имя обязано смениться: щелчок, начатый на прежней, к ней не относится.
        let note = state.pointing.shown().map(|note| note.number);
        let right = UiBuilder::new()
            .id(Id::new(("status_bar_right", note)))
            .layout(Layout::right_to_left(Align::Center));
        row.scope_builder(right, |right| {
            right.add_space(SIDE_INSET);
            right.label(quiet("Fasticreator 0.1".to_owned()));
            let answered = program_notes::show(right, &state.pointing, waits_for, config);
            wish = answered.map(StatusWish::Note).or(wish);
        });
    });
    wish
}
