//! Поле текста титра. Картинка меняется с каждой буквой, Enter начинает новую строку.
//! Выделенные в поле буквы получают свой шрифт, размер и цвет.
use super::{
    super::{creative::small_button, rows::header, selection_view::PropertyValue},
    TitleRequest,
    rows::TitleRows,
};
use crate::widgets::deed;
use crate::widgets::spoken;
use crate::{model::text, state::title_tool::TextSelection, widgets::icons::IconKind};
use egui::{Key, TextEdit, Ui, text::CharIndex};

const TEXT_ROWS: usize = 2;
const TEXT_RIGHT_MARGIN: f32 = 12.0;
/// Сколько букв выделенного показать в строке о нём.
const SHOWN_LETTERS: usize = 14;

/// Текст на момент, когда поле получило фокус: к нему возвращает `Escape`.
#[derive(Debug, Clone, Default, PartialEq)]
struct TextBefore(String);

/// Показывает поле. `Escape` возвращает текст, с которого начали. При смене выделения или
/// значения документа незаконченный набор забывается.
pub(super) fn text_editor(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let value = rows.selection.text_value();
    if let Some(text) = field(ui, &value, rows) {
        rows.apply(text::TextEdit::Write(text));
    }
}

fn field(
    ui: &mut Ui,
    value: &PropertyValue<String>,
    rows: &mut TitleRows<'_, '_>,
) -> Option<String> {
    let id = ui.make_persistent_id("text-content");
    let current = value.single().cloned().unwrap_or_default();
    let before = ui.data(|data| data.get_temp::<TextBefore>(id));
    let mut text = current.clone();
    let mut editor = TextEdit::multiline(&mut text)
        .id(id)
        .desired_rows(TEXT_ROWS)
        .desired_width(ui.available_width() - TEXT_RIGHT_MARGIN);
    if value.is_mixed() {
        editor = editor.hint_text("Mixed — type to replace");
    }
    let enabled = rows.availability.is_enabled();
    let output = spoken::called(ui, "Text", |ui| {
        ui.add_enabled_ui(enabled, |ui| editor.show(ui)).inner
    });
    let selected = output
        .cursor_range
        .map(|range| byte_range(&text, range.as_sorted_char_range()));
    let response = output
        .response
        .response
        .on_hover_text("Text content. Select letters to style them separately.");
    if !enabled {
        return None;
    }
    if response.gained_focus() {
        ui.data_mut(|data| data.insert_temp(id, TextBefore(current.clone())));
    }
    if response.lost_focus() {
        rows.edits.drag.typing_finished = true;
        ui.data_mut(|data| data.remove_temp::<TextBefore>(id));
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            return before.map(|TextBefore(text)| text);
        }
    }
    // Ушли к ручкам — выделение остаётся: за этим буквы и выделяли.
    if response.has_focus()
        && let Some(range) = selected
        && let Some(clip) = rows.selection.single_clip()
        && rows.part.clone().unwrap_or(0..0)
            != if range.is_empty() {
                0..0
            } else {
                range.clone()
            }
    {
        let clip = clip.id();
        rows.edits.title = Some(TitleRequest::Select(TextSelection { clip, range }));
    }
    (text != current).then_some(text)
}

/// Байты строки по номерам букв.
fn byte_range(text: &str, letters: std::ops::Range<CharIndex>) -> text::TextRange {
    let byte = |letter: CharIndex| {
        text.char_indices()
            .nth(letter.0)
            .map_or(text.len(), |(byte, _)| byte)
    };
    byte(letters.start)..byte(letters.end)
}

/// Заголовок раздела. Пока выделены буквы, справа сказано, чему достанутся шрифт и цвет ниже:
/// отдельная строка сдвигала бы ручки прямо под рукой.
pub(super) fn heading(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    header(ui, rows.config, "Text", |end| {
        if let Some(range) = rows.part.clone() {
            part_note(end, rows, range);
        }
    });
}

/// Рисуется справа налево: кнопки, потом подпись.
fn part_note(end: &mut Ui, rows: &mut TitleRows<'_, '_>, range: text::TextRange) {
    let (availability, config) = (rows.availability, rows.config);
    let whole = "Style the whole text";
    let is_pressed = deed::leading(end, deed::STAYS_HERE, |end| {
        small_button(end, IconKind::Close, whole, availability, config)
    });
    if is_pressed {
        rows.edits.title = Some(TitleRequest::Deselect);
    }
    let has_own_look = rows.selection.single_clip().is_some_and(|clip| {
        clip.text_presentation().is_some_and(|title| {
            let mut parts = title.parts().as_slice().iter().map(|part| &part.range);
            parts.any(|part| part.start < range.end && range.start < part.end)
        })
    });
    let reset = "Match the rest of the text";
    if has_own_look
        && deed::leading(end, &["title.reset_part"], |end| {
            small_button(end, IconKind::Reset, reset, availability, config)
        })
    {
        rows.apply(text::TextEdit::ResetPart {
            range: range.clone(),
        });
    }
    let text = rows.selection.text_value();
    let letters = text.single().and_then(|text| text.get(range));
    let name = shortened(letters.unwrap_or_default());
    end.colored_label(config.theme.accent, format!("Styling “{name}”"));
}

/// Начало выделенного одной строкой.
fn shortened(letters: &str) -> String {
    let one_line = letters.chars().map(|letter| match letter {
        '\n' => ' ',
        letter => letter,
    });
    let mut name: String = one_line.take(SHOWN_LETTERS).collect();
    if letters.chars().count() > SHOWN_LETTERS {
        name.push('…');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_become_bytes_of_the_string() {
        let range = |from, to| byte_range("Привет 🙂!", CharIndex(from)..CharIndex(to));
        assert_eq!(range(0, 6), 0..12);
        assert_eq!(range(7, 8), 13..17);
        assert_eq!(range(8, 90), 17..18);
    }
}
