//! Поле, в котором исправляют слова прямо на их месте в тексте.
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::keyboard::take_keyboard;
use crate::{
    config::AppConfig,
    model::speech_fixes::SpeechFix,
    state::speech_selection::Correctable,
    ui::left_library::{LibraryAction, SpeechCorrection, TranscriptAction},
};
use egui::{
    Area, Context, FontId, Id, Key, Order, Pos2, Response, TextEdit, Ui, Vec2, WidgetInfo,
    WidgetType,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
};

const TEXT_SIZE: f32 = 13.0;
const LEAST_WIDTH: f32 = 110.0;
/// Запас справа: исправленное часто длиннее.
const ROOM_TO_TYPE: f32 = 40.0;
/// Рамка поля вокруг текста: буквы остаются там же, где стояли.
const FRAME: Vec2 = Vec2::new(8.0, 6.0);

/// Набранное, пока поле открыто. Другое слово начинается с чистого листа.
#[derive(Clone)]
struct Draft {
    words: (i64, i64),
    text: String,
    /// Старые слова уже выделены: набранное встанет вместо них.
    is_selected: bool,
}

const MEMORY: &str = "speech correction";

fn field_id() -> Id {
    Id::new(MEMORY).with("field")
}

/// Отдаёт клавиатуру полю, которое нарисуют в следующем кадре: набранное до него не достанется сочетаниям окна. Зовёт тот, кто просит
/// исправить слова.
pub(super) fn open(context: &Context) {
    take_keyboard(context, field_id());
}

/// `at` — верхний левый угол исправляемых слов.
pub(super) fn show(
    ui: &Ui,
    at: Pos2,
    words: &Correctable<'_>,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let context = ui.ctx();
    let memory = Id::new(MEMORY);
    let key = (words.start.ticks(), words.end.ticks());
    let known = context.data(|data| data.get_temp::<Draft>(memory));
    let known = known.filter(|draft| draft.words == key);
    let is_new = known.is_none();
    let mut draft = known.unwrap_or_else(|| Draft {
        words: key,
        text: words.text.to_owned(),
        is_selected: false,
    });
    // Выделяют до того, как поле прочтёт набранное: первая же буква заменит прежние слова.
    if !draft.is_selected {
        select_all(context, field_id(), &draft.text);
    }
    let response = field(ui, memory, at, &mut draft.text, config);
    let response = response.about([protocol::ObjectId::Media(words.media.value())]);
    if is_new {
        response.request_focus();
    }
    // Без фокуса поле забывает выделение, поэтому выделенным оно считается только с фокусом.
    draft.is_selected |= response.has_focus();
    if is_new || !response.lost_focus() {
        context.data_mut(|data| data.insert_temp(memory, draft));
        return;
    }
    context.data_mut(|data| data.remove::<Draft>(memory));
    let is_cancelled = ui.input(|input| input.key_pressed(Key::Escape));
    let fix = SpeechFix::new(words.start, words.end, &draft.text);
    // Пустое поле ничего не значит: чтобы слов не было, их вырезают.
    let fix = fix.filter(|fix| !is_cancelled && fix.text() != words.text);
    let action = fix.map_or(TranscriptAction::StopCorrecting, |fix| {
        TranscriptAction::Fix(SpeechCorrection {
            media: words.media,
            heard: words.heard,
            fix,
        })
    });
    actions.push(LibraryAction::Transcript(action));
}

fn field(ui: &Ui, memory: Id, at: Pos2, text: &mut String, config: &AppConfig) -> Response {
    let font = FontId::proportional(TEXT_SIZE);
    let ink = config.theme.text_primary;
    let measured = ui.painter().layout_no_wrap(text.clone(), font.clone(), ink);
    let width = (measured.size().x + ROOM_TO_TYPE).max(LEAST_WIDTH);
    let area = Area::new(memory.with("area"))
        .order(Order::Foreground)
        .fixed_pos(at - FRAME);
    let area = area.show(ui.ctx(), |ui| {
        let frame = egui::Frame::popup(ui.style()).inner_margin(egui::Margin::symmetric(4, 2));
        let edit = TextEdit::singleline(text)
            .id(field_id())
            .font(font)
            .desired_width(width);
        let drawn = frame.show(ui, |ui| ui.add(edit));
        let named = WidgetInfo::labeled(WidgetType::TextEdit, true, "Correct the words");
        drawn.inner.widget_info(|| named.clone());
        drawn.inner.leads_to(&["media.fix_speech"])
    });
    area.inner
}

fn select_all(context: &Context, field: Id, text: &str) {
    let mut state = TextEditState::load(context, field).unwrap_or_default();
    let end = CCursor::new(text.chars().count());
    let all = CCursorRange::two(CCursor::new(0), end);
    state.cursor.set_char_range(Some(all));
    state.store(context, field);
}
