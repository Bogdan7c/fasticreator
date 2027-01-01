//! Речь монтажа строками. Щелчок по слову переводит к нему курсор и выделяет слово, протяжка
//! выделяет несколько, двойной щелчок открывает слово для исправления.
use super::{
    correcting,
    dressing::{self, Chips, Dressed, LineLook},
};
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::hand::hand_modifiers;
use crate::{
    config::AppConfig,
    model::time::Time,
    spoken::{TranscriptLine, WordKey},
    state::{
        UiState, format_timecode_compact,
        last_choice::LastChoice,
        speech_selection::{WordSpan, piece_of},
    },
    theme::shape::SMALL_RADIUS,
    ui::{
        left_library::{LibraryAction, TranscriptAction},
        notices,
    },
};
use egui::{FontId, Galley, PointerButton, Pos2, Rect, Response, Sense, Ui, Vec2};
use std::sync::Arc;

const TIME_SIZE: f32 = 11.0;
pub(super) const TEXT_SIZE: f32 = 13.0;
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
    dressed: Dressed,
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
    let chips = state.transcript.gaps.as_ref().map(Chips::of);
    let chips = chips.unwrap_or_default();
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
            chips: &chips,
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
        dressing::press_chips(ui, &row.dressed, &row.text, row.text_at, actions);
        if state.speech_selection.is_correcting()
            && let Some(words) = selected.and_then(|words| words.correctable())
            && let Some(first) = selected.and_then(|words| words.first_in(index))
        {
            let letters = row.dressed.letters_before(line.words[first].text.start);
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
    // Выбирали с тех пор другое — выделение начинается заново, как у ключей.
    let is_last = state.last_choice() == LastChoice::Words;
    let span = state.speech_selection.span().filter(|_| is_last);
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
    if ui.input(hand_modifiers).shift {
        extend_selection(key, row.index, shown, state, actions);
        return;
    }
    ask(TranscriptAction::GoTo(line.words[word].start));
    if let Some(piece) = piece_of(line, word) {
        ask(TranscriptAction::Select(piece));
    }
    if response.was_double_clicked() {
        correcting::open(ui.ctx());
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

fn show_line(
    ui: &mut Ui,
    index: usize,
    line: &TranscriptLine,
    look: LineLook<'_>,
    config: &AppConfig,
) -> (Row, Response) {
    let theme = &config.theme;
    let width = ui.available_width();
    let (dressed, mut job) = Dressed::of(index, line, &look, theme);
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
    let response = response.leads_to(&["player.seek", "media.fix_speech"]);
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
        dressed,
    };
    (row, response)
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
    let byte = row.dressed.byte_of_line(letter);
    let begun = line.words.partition_point(|word| word.text.start <= byte);
    (!line.words.is_empty()).then(|| begun.saturating_sub(1))
}
