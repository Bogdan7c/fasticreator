//! Поле текста титра. Картинка меняется с каждой буквой, Enter начинает новую строку.
//! Выделенные в поле буквы получают свой шрифт, размер и цвет.
use super::{
    super::{creative::small_button, selection_view::PropertyValue},
    TitleRequest,
    rows::TitleRows,
};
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
    let output = ui.add_enabled_ui(enabled, |ui| editor.show(ui)).inner;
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

/// Строка о выделенных буквах: чему достанутся шрифт и цвет ниже.
pub(super) fn part_line(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let Some(range) = rows.part.clone() else {
        return;
    };
    let text = rows.selection.text_value();
    let letters = text.single().and_then(|text| text.get(range.clone()));
    let mut name: String = letters
        .unwrap_or_default()
        .chars()
        .map(|letter| if letter == '\n' { ' ' } else { letter })
        .take(SHOWN_LETTERS)
        .collect();
    if letters.is_some_and(|letters| letters.chars().count() > SHOWN_LETTERS) {
        name.push('…');
    }
    ui.horizontal(|row| {
        row.colored_label(rows.config.theme.accent, format!("Styling “{name}”"));
        let own = rows.selection.single_clip().is_some_and(|clip| {
            clip.text_presentation().is_some_and(|title| {
                let parts = title.parts().as_slice().iter();
                parts
                    .map(|part| &part.range)
                    .any(|part| part.start < range.end && range.start < part.end)
            })
        });
        let (availability, config) = (rows.availability, rows.config);
        let reset = "Match the rest of the text";
        if own && small_button(row, IconKind::Reset, reset, availability, config) {
            rows.apply(text::TextEdit::ResetPart { range });
        }
        if small_button(
            row,
            IconKind::Close,
            "Style the whole text",
            availability,
            config,
        ) {
            rows.edits.title = Some(TitleRequest::Deselect);
        }
    });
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
