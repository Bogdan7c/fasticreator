//! Тонкая служебная полоса внизу окна: параметры проекта и последний отклик команды.

use egui::{
    Align, CursorIcon, FontSelection, Id, Label, Layout, RichText, Sense, Ui, UiBuilder, Vec2,
    WidgetText,
};

use super::{program_notes, works_strip};
use crate::config::AppConfig;
use crate::model::project::Project;
use crate::state::{UiState, pointing::NoteWish, proxies::ProxyProgress, works::AwaitedNumber};
use crate::widgets::deed::LeadsTo as _;

const TEXT_SIZE: f32 = 11.0;
/// Подписи стоят на одной линии с содержимым панелей над ними.
const SIDE_INSET: f32 = 18.0;
const GROUP_GAP: f32 = 16.0;

/// О чём просит человек.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusWish {
    /// Щёлкнули по размеру кадра: его хотят сменить.
    ProjectSettings,
    /// Щёлкнули по знаку глубокой записи: где её убавить.
    Diagnostics,
    /// Ответ на подпись чужой программы.
    Note(NoteWish),
    /// Работа больше не нужна.
    StopWork(AwaitedNumber),
    /// Щёлкнули по итогу видео: его хотят разглядеть.
    Exports,
    /// Согласились на то, что предлагает сообщение.
    Offer,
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
        if state.is_recording_deeply {
            let sign = RichText::new("Deep recording").size(TEXT_SIZE);
            let sign = Label::new(sign.color(config.theme.accent)).sense(Sense::click());
            let sign = row.add(sign).on_hover_cursor(CursorIcon::PointingHand);
            let about =
                "The editor records every frame in detail. This makes it slower. Click to change";
            if sign.on_hover_text(about).clicked() {
                wish = Some(StatusWish::Diagnostics);
            }
        }
        let stopped = works_strip::show(row, &state.works, config);
        wish = stopped.map(StatusWish::StopWork).or(wish);
        // Имя у этой части своё: слева надписи приходят и гаснут, и от их числа кнопка меняла бы имя, теряя начатый щелчок. А с новой
        // подсветкой имя обязано смениться: щелчок, начатый на прежней, к ней не относится.
        let note = state.pointing.shown().map(|note| note.number);
        let right_to_left = Layout::right_to_left(Align::Center);
        let right = UiBuilder::new()
            .id(Id::new(("status_bar_right", note)))
            .layout(right_to_left);
        row.scope_builder(right, |right| {
            right.add_space(SIDE_INSET);
            right.label(quiet("Fasticreator 0.1".to_owned()));
            let mut room = right.available_size();
            if state.last_notice.is_some() {
                // Сообщению тоже нужно место: длинная подпись его не вытесняет.
                room.x *= config.layout.pointing.beside_notice;
            }
            let answered = right.allocate_ui_with_layout(room, right_to_left, |note| {
                program_notes::show(note, &state.pointing, waits_for, config)
            });
            wish = answered.inner.map(StatusWish::Note).or(wish);
            // Сообщению — всё, что осталось между соседями.
            let opened = right.with_layout(Layout::left_to_right(Align::Center), |rest| {
                notice(rest, state, config)
            });
            wish = opened.inner.or(wish);
        });
    });
    wish
}

/// Сообщение живёт несколько секунд и должно быть заметно, пока оно есть. Длинное обрезано, а целиком — в подсказке, вместе с
/// подробностью.
fn notice(ui: &mut Ui, state: &UiState, config: &AppConfig) -> Option<StatusWish> {
    let text = state.last_notice.as_ref()?;
    let shown = RichText::new(text)
        .size(TEXT_SIZE)
        .color(config.theme.text_primary);
    let shown = Label::new(shown).truncate().show_tooltip_when_elided(false);
    let leads_to_exports = state.exports_told.as_ref() == Some(text);
    let offer = state.notice_offer();
    let mut is_taken = false;
    let label = if let Some(offer) = offer {
        // Кнопка стоит сразу за словами. Длинные слова уступают ей место: без неё сообщение остаётся жалобой.
        let button = RichText::new(offer.label()).size(TEXT_SIZE);
        let width = WidgetText::from(button.clone())
            .into_galley(ui, None, f32::INFINITY, FontSelection::Default)
            .size()
            .x;
        let room = width + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
        let words = Vec2::new(
            (ui.available_width() - room).max(0.0),
            ui.available_height(),
        );
        let line = Layout::left_to_right(Align::Center);
        let label = ui.allocate_ui_with_layout(words, line, |place| place.add(shown));
        let button = ui.button(button).leads_to(offer.leads_to());
        let button = button.on_hover_text(offer.hint());
        is_taken = button.clicked();
        label.inner
    } else if leads_to_exports {
        let label = ui.add(shown.sense(Sense::click()));
        label.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        ui.add(shown)
    };
    let label = match state.notice_detail() {
        Some(detail) => label.on_hover_text(format!("{text}\n{detail}")),
        None => label.on_hover_text(text),
    };
    if is_taken {
        return Some(StatusWish::Offer);
    }
    (leads_to_exports && label.clicked()).then_some(StatusWish::Exports)
}
