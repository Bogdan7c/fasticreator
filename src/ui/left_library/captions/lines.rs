//! Речь монтажа строками. Щелчок по слову переводит к нему курсор и выделяет слово, протяжка
//! выделяет несколько, двойной щелчок открывает слово для исправления.
use super::correcting;
use crate::{
    config::AppConfig,
    model::time::Time,
    state::{
        UiState, format_timecode_compact,
        speech_selection::{SelectedWords, WordKey, WordSpan, piece_of},
        transcript::TranscriptLine,
    },
    theme::{AppTheme, shape::SMALL_RADIUS},
    ui::{
        left_library::{LibraryAction, TranscriptAction},
        notices,
    },
};
use egui::{
    Color32, FontId, Galley, PointerButton, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2,
    text::{LayoutJob, TextFormat},
};
use std::{ops::Range, sync::Arc};

const TIME_SIZE: f32 = 11.0;
const TEXT_SIZE: f32 = 13.0;
/// Место под время в начале строки: хватает и для часов.
const TIME_WIDTH: f32 = 52.0;
const LINE_INSET: Vec2 = Vec2::new(6.0, 5.0);
/// Насколько быстро список едет за указателем, который увели за край при выделении.
const EDGE_SCROLL_SPEED: f32 = 8.0;

/// Какие фразы показать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    All,
    /// Только найденные: соседних на экране нет, поэтому выделение не выходит за фразу.
    Found,
}

/// Фраза на экране.
struct Row {
    index: usize,
    place: Rect,
    text_at: Pos2,
    text: Arc<Galley>,
}

/// Рисует фразы с их номерами во всём тексте.
pub(super) fn show<'a>(
    ui: &mut Ui,
    lines: impl Iterator<Item = (usize, &'a TranscriptLine)>,
    shown: Shown,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let playhead = state.player.playhead();
    let all = &state.transcript.lines;
    let selected = state.speech_selection.words(all);
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut spoken_now = None;
    let mut dragged_over = None;
    let mut is_dragging = false;
    let pointer = ui.input(|input| input.pointer.interact_pos());
    for (index, line) in lines {
        let is_spoken = line.start <= playhead && playhead < line.end;
        let look = LineLook {
            moment: is_spoken.then_some(playhead),
            selected: selected.as_ref(),
        };
        let (row, response) = show_line(ui, index, line, look, config);
        if is_spoken {
            spoken_now = Some((line.start, row.place));
        }
        is_dragging |= response.dragged_by(PointerButton::Primary);
        if let Some(at) = pointer.filter(|at| row.place.y_range().contains(at.y)) {
            dragged_over = pointed_word(line, &row, at, Beside::Nearest).map(|word| (index, word));
        }
        follow_pointer(ui, line, &row, &response, state, shown, actions);
        if state.speech_selection.is_correcting()
            && let Some(words) = selected.and_then(|words| words.correctable())
            && let Some(first) = selected.and_then(|words| words.first_in(index))
        {
            let letters = chars_before(&line.text, line.words[first].text.start);
            let at = row.text.pos_from_cursor(egui::text::CCursor::new(letters));
            let at = row.text_at + at.min.to_vec2();
            correcting::show(ui, at, &words, config, actions);
        }
    }
    if is_dragging {
        extend_to(ui, dragged_over, shown, state, actions);
    } else {
        follow_speech(ui, spoken_now);
    }
}

/// Протяжка дошла до слова под указателем. У края списка он едет дальше сам.
fn extend_to(
    ui: &Ui,
    over: Option<(usize, usize)>,
    shown: Shown,
    state: &UiState,
    actions: &mut Vec<LibraryAction>,
) {
    if shown == Shown::All
        && let Some(at) = ui.input(|input| input.pointer.interact_pos())
    {
        let view = ui.clip_rect();
        let beyond = (view.top() - at.y).max(0.0) - (at.y - view.bottom()).max(0.0);
        if beyond != 0.0 {
            ui.scroll_with_delta(Vec2::new(0.0, beyond.signum() * EDGE_SCROLL_SPEED));
            ui.ctx().request_repaint();
        }
    }
    let Some((row, word)) = over else { return };
    let head = WordKey::of(&state.transcript.lines[row].words[word]);
    extend_selection(head, row, shown, state, actions);
}

/// Продолжает выделение до слова `head` из фразы `row`.
fn extend_selection(
    head: WordKey,
    row: usize,
    shown: Shown,
    state: &UiState,
    actions: &mut Vec<LibraryAction>,
) {
    let span = state.speech_selection.span();
    let anchor = span.map_or(head, |span| span.anchor);
    let is_here = |key: WordKey| {
        let mut words = state.transcript.lines[row].words.iter();
        words.any(|word| WordKey::of(word) == key)
    };
    if shown == Shown::Found && !is_here(anchor) {
        return;
    }
    let next = WordSpan { anchor, head };
    if span != Some(next) {
        actions.push(LibraryAction::Transcript(TranscriptAction::Select(next)));
    }
}

/// Щелчки и начало протяжки по одной фразе.
fn follow_pointer(
    ui: &Ui,
    line: &TranscriptLine,
    row: &Row,
    response: &Response,
    state: &UiState,
    shown: Shown,
    actions: &mut Vec<LibraryAction>,
) {
    let mut ask = |action| actions.push(LibraryAction::Transcript(action));
    if response.drag_started_by(PointerButton::Primary) {
        let origin = ui.input(|input| input.pointer.press_origin());
        let word = origin.and_then(|at| pointed_word(line, row, at, Beside::Nearest));
        if let Some(word) = word {
            ask(TranscriptAction::Select(WordSpan::single(WordKey::of(
                &line.words[word],
            ))));
        }
        return;
    }
    if !response.clicked() {
        return;
    }
    let pointed = response.interact_pointer_pos();
    let word = pointed.and_then(|at| pointed_word(line, row, at, Beside::Nothing));
    let Some(word) = word else {
        // Время слева и поля вокруг относятся ко всей фразе.
        ask(TranscriptAction::GoTo(line.start));
        return;
    };
    let key = WordKey::of(&line.words[word]);
    if ui.input(|input| input.modifiers.shift) {
        extend_selection(key, row.index, shown, state, actions);
        return;
    }
    ask(TranscriptAction::GoTo(line.words[word].start));
    if let Some(piece) = piece_of(line, word) {
        ask(TranscriptAction::Select(piece));
    }
    if response.double_clicked() {
        ask(TranscriptAction::Correct);
    }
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

/// Что особенного в строке прямо сейчас.
struct LineLook<'a> {
    /// Курсор, если фраза сейчас звучит.
    moment: Option<Time>,
    selected: Option<&'a SelectedWords<'a>>,
}

fn show_line(
    ui: &mut Ui,
    index: usize,
    line: &TranscriptLine,
    look: LineLook<'_>,
    config: &AppConfig,
) -> (Row, Response) {
    let theme = &config.theme;
    let width = ui.available_width();
    let mut job = dressed_text(index, line, &look, theme);
    job.wrap.max_width = (width - TIME_WIDTH - LINE_INSET.x * 2.0).max(1.0);
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let size = Vec2::new(width, text.size().y + LINE_INSET.y * 2.0);
    let (place, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let corner = place.min + LINE_INSET;
    let text_at = corner + Vec2::new(TIME_WIDTH, 0.0);
    if ui.is_rect_visible(place) {
        let painter = ui.painter_at(place);
        let fill = match (look.moment.is_some(), response.hovered()) {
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
        painter.galley(text_at, text.clone(), theme.text_primary);
    }
    let label = || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &line.text);
    response.widget_info(label);
    let response = if line.is_doubtful {
        response.on_hover_text(notices::DOUBTFUL_LINE)
    } else {
        response
    };
    let row = Row {
        index,
        place,
        text_at,
        text,
    };
    (row, response)
}

/// Текст фразы: звучащее слово цветом акцента, выделенные на подложке, вырезанные зачёркнуты.
fn dressed_text(
    index: usize,
    line: &TranscriptLine,
    look: &LineLook<'_>,
    theme: &AppTheme,
) -> LayoutJob {
    let ink = if line.is_doubtful {
        theme.text_secondary
    } else {
        theme.text_primary
    };
    let spoken = look.moment.and_then(|at| line.word_at(at));
    let is_selected = |word: usize| {
        let mut selected = look.selected.into_iter();
        selected.any(|words| words.contains(index, word))
    };
    let mut job = LayoutJob::default();
    let mut append = |range: Range<usize>, color: Color32, background: Color32, is_cut: bool| {
        let Some(part) = line.text.get(range).filter(|part| !part.is_empty()) else {
            return;
        };
        let mut format = TextFormat::simple(FontId::proportional(TEXT_SIZE), color);
        format.background = background;
        if is_cut {
            format.strikethrough = Stroke::new(1.0, color);
        }
        job.append(part, 0.0, format);
    };
    let backing = |is_on: bool| {
        if is_on {
            theme.accent_soft
        } else {
            Color32::TRANSPARENT
        }
    };
    let mut reached = 0;
    for (place, word) in line.words.iter().enumerate() {
        // Подложка не рвётся на пробелах между выделенными словами.
        let is_joined = place > 0 && is_selected(place - 1) && is_selected(place);
        append(reached..word.text.start, ink, backing(is_joined), false);
        let color = if word.cut.is_some() {
            // На подложке самый бледный цвет уже не прочесть.
            if is_selected(place) {
                theme.text_secondary
            } else {
                theme.text_disabled
            }
        } else if spoken.as_ref() == Some(&word.text) {
            theme.accent
        } else {
            ink
        };
        let background = backing(is_selected(place));
        append(word.text.clone(), color, background, word.cut.is_some());
        reached = word.text.end;
    }
    append(reached..line.text.len(), ink, Color32::TRANSPARENT, false);
    job
}

/// Что ответить, если указали мимо слов.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Beside {
    Nothing,
    Nearest,
}

/// Номер слова под указателем. Пока места слов неизвестны — `None`.
fn pointed_word(line: &TranscriptLine, row: &Row, at: Pos2, beside: Beside) -> Option<usize> {
    let at = at - row.text_at;
    if beside == Beside::Nothing && !row.text.rect.contains(at.to_pos2()) {
        return None;
    }
    let letter = row.text.cursor_from_pos(at).index.0;
    let mut letters = line.text.char_indices();
    let byte = letters
        .nth(letter)
        .map_or(line.text.len(), |(byte, _)| byte);
    let begun = line.words.partition_point(|word| word.text.start <= byte);
    (!line.words.is_empty()).then(|| begun.saturating_sub(1))
}

/// Сколько букв стоит перед байтом `byte`.
fn chars_before(text: &str, byte: usize) -> usize {
    text.char_indices().take_while(|(at, _)| *at < byte).count()
}
