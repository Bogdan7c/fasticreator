//! Речь монтажа строками: звучащее слово выделено, щелчок по слову переводит к нему курсор.
use crate::{
    config::AppConfig,
    model::time::Time,
    state::{UiState, format_timecode_compact, transcript::TranscriptLine},
    theme::shape::SMALL_RADIUS,
    ui::{
        left_library::{LibraryAction, TranscriptAction},
        notices,
    },
};
use egui::{
    Color32, FontId, Galley, Pos2, Rect, Sense, Ui, Vec2,
    text::{LayoutJob, TextFormat},
};
use std::{ops::Range, sync::Arc};

const TIME_SIZE: f32 = 11.0;
const TEXT_SIZE: f32 = 13.0;
/// Место под время в начале строки: хватает и для часов.
const TIME_WIDTH: f32 = 52.0;
const LINE_INSET: Vec2 = Vec2::new(6.0, 5.0);

pub(super) fn show<'a>(
    ui: &mut Ui,
    lines: impl Iterator<Item = &'a TranscriptLine>,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let playhead = state.player.playhead();
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut spoken_now = None;
    for line in lines {
        let is_spoken = line.start <= playhead && playhead < line.end;
        let moment = is_spoken.then_some(playhead);
        let place = show_line(ui, line, moment, config, actions);
        if is_spoken {
            spoken_now = Some((line.start, place));
        }
    }
    follow_speech(ui, spoken_now);
}

/// Прокручивает список к фразе, которая зазвучала только что. Пока звучит та же фраза, список
/// можно листать куда угодно.
fn follow_speech(ui: &Ui, spoken: Option<(Time, Rect)>) {
    let id = ui.id().with("spoken line");
    let previous = ui.data(|memory| memory.get_temp::<Time>(id));
    let Some((start, place)) = spoken else { return };
    if previous != Some(start) {
        ui.data_mut(|memory| memory.insert_temp(id, start));
        // Без выравнивания: видимая и так строка с места не сдвинется.
        ui.scroll_to_rect(place, None);
    }
}

/// Рисует фразу и отвечает, где она стоит. `moment` — курсор, если фраза сейчас звучит.
fn show_line(
    ui: &mut Ui,
    line: &TranscriptLine,
    moment: Option<Time>,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) -> Rect {
    let theme = &config.theme;
    let width = ui.available_width();
    let ink = if line.is_doubtful {
        theme.text_secondary
    } else {
        theme.text_primary
    };
    let spoken = moment.and_then(|at| line.word_at(at));
    let mut job = colored_text(&line.text, spoken, ink, theme.accent);
    job.wrap.max_width = (width - TIME_WIDTH - LINE_INSET.x * 2.0).max(1.0);
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = Vec2::new(width, text.size().y + LINE_INSET.y * 2.0);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    let corner = place.min + LINE_INSET;
    let text_at = corner + Vec2::new(TIME_WIDTH, 0.0);
    if ui.is_rect_visible(place) {
        let painter = ui.painter_at(place);
        let fill = match (moment.is_some(), response.hovered()) {
            (true, _) => Some(theme.surface_selected),
            (false, true) => Some(theme.surface_hover),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            painter.rect_filled(place, SMALL_RADIUS, fill);
        }
        let time = format_timecode_compact(line.start);
        let font = FontId::monospace(TIME_SIZE);
        // Время мельче текста: опущенное на половину разницы, оно стоит вровень с ним.
        let time_at = Pos2::new(corner.x, corner.y + (TEXT_SIZE - TIME_SIZE) / 2.0);
        painter.text(
            time_at,
            egui::Align2::LEFT_TOP,
            time,
            font,
            theme.text_secondary,
        );
        painter.galley(text_at, text.clone(), ink);
    }
    let label = || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &line.text);
    response.widget_info(label);
    let response = if line.is_doubtful {
        response.on_hover_text(notices::DOUBTFUL_LINE)
    } else {
        response
    };
    if response.clicked() {
        let pointed = response.interact_pointer_pos();
        let start = pointed.and_then(|at| pointed_word(line, &text, at - text_at));
        let go = TranscriptAction::GoTo(start.unwrap_or(line.start));
        actions.push(LibraryAction::Transcript(go));
    }
    place
}

/// Текст фразы, где байты `spoken` другого цвета.
fn colored_text(
    text: &str,
    spoken: Option<Range<usize>>,
    ink: Color32,
    accent: Color32,
) -> LayoutJob {
    let spoken = spoken.unwrap_or_default();
    let mut job = LayoutJob::default();
    let parts = [
        (0..spoken.start, ink),
        (spoken.clone(), accent),
        (spoken.end..text.len(), ink),
    ];
    for (range, color) in parts {
        if let Some(part) = text.get(range).filter(|part| !part.is_empty()) {
            let font = FontId::proportional(TEXT_SIZE);
            job.append(part, 0.0, TextFormat::simple(font, color));
        }
    }
    job
}

/// Начало слова под указателем. `None` — указали мимо слов или места слов неизвестны.
fn pointed_word(line: &TranscriptLine, shown: &Arc<Galley>, at: Vec2) -> Option<Time> {
    // Время слева и поля вокруг относятся ко всей фразе.
    if !shown.rect.contains(at.to_pos2()) {
        return None;
    }
    let letter = shown.cursor_from_pos(at).index.0;
    let byte = line
        .text
        .char_indices()
        .nth(letter)
        .map_or(line.text.len(), |(byte, _)| byte);
    let words = line.words.iter();
    let word = words.rev().find(|word| word.text.start <= byte);
    word.or(line.words.first()).map(|word| word.start)
}
