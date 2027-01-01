//! Поле времени под просмотром: показывает позицию и ведёт к набранной.
//!
//! Щелчок выделяет всё, набор заменяет, Enter переходит, Escape возвращает прежнее.
//! Понимает полный таймкод, его короткую запись и сдвиг от курсора: `515`, `5:15`, `+10`, `-2:00`.

use crate::widgets::spoken;
use egui::{Key, TextEdit, Ui, Vec2, text::CCursor, text::CCursorRange};

use crate::config::AppConfig;
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::state::{TimecodeParseError, format_timecode, parse_timecode};
use crate::theme::fonts;

/// Ключ черновика в памяти egui.
const DRAFT_KEY: &str = "preview_timecode_draft";
pub(super) const FIELD_SIZE: Vec2 = Vec2::new(100.0, 24.0);
const HINT: &str = "Go to time: 5:15 is 5 s 15 frames, +10 is 10 frames on";
pub(super) const UNREADABLE: &str =
    "Could not read this time. Try 5:15 for 5 seconds 15 frames, or +10 to move 10 frames on.";

/// Чем закончился набор, подтверждённый клавишей Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TimecodeEntry {
    GoTo(Time),
    Unreadable,
}

pub(super) fn show(
    ui: &mut Ui,
    playhead: Time,
    frame_rate: FrameRate,
    config: &AppConfig,
) -> Option<TimecodeEntry> {
    let id = ui.make_persistent_id(DRAFT_KEY);
    // Черновик живёт, пока идёт набор: иначе поле следует за позицией.
    let typed = ui.data(|data| data.get_temp::<String>(id));
    let mut draft = typed.unwrap_or_else(|| format_timecode(playhead, frame_rate));
    let field = TextEdit::singleline(&mut draft)
        .hint_text("HH:MM:SS:FF")
        .font(fonts::digits(12.5))
        .horizontal_align(egui::Align::Center)
        .vertical_align(egui::Align::Center)
        .text_color(config.theme.text_primary)
        .id(id);
    let response = spoken::called(ui, "Time", |ui| ui.add_sized(FIELD_SIZE, field));
    let response = response.on_hover_text(HINT);
    if response.gained_focus() {
        select_all(ui, id, &draft);
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, draft));
        return None;
    }
    ui.data_mut(|data| data.remove_temp::<String>(id));
    let submitted = response.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    submitted.then(|| match read_entry(&draft, playhead, frame_rate) {
        Ok(at) => TimecodeEntry::GoTo(at),
        Err(_) => TimecodeEntry::Unreadable,
    })
}

/// Знак впереди означает сдвиг от курсора, без знака — место в проекте.
fn read_entry(
    text: &str,
    playhead: Time,
    frame_rate: FrameRate,
) -> Result<Time, TimecodeParseError> {
    let text = text.trim();
    let shifted = |distance: &str, direction: i64| {
        let distance = parse_timecode(distance, frame_rate)?.ticks();
        let target = playhead.ticks().saturating_add(distance * direction);
        Ok(Time::from_ticks(target.max(0)))
    };
    if let Some(distance) = text.strip_prefix('+') {
        shifted(distance, 1)
    } else if let Some(distance) = text.strip_prefix(['-', '−']) {
        shifted(distance, -1)
    } else {
        parse_timecode(text, frame_rate)
    }
}

fn select_all(ui: &Ui, id: egui::Id, text: &str) {
    let mut editor = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
    let end = CCursor::new(text.chars().count());
    let everything = CCursorRange::two(CCursor::new(0), end);
    editor.cursor.set_char_range(Some(everything));
    TextEdit::store_state(ui.ctx(), id, editor);
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable as _};

    fn rate() -> FrameRate {
        FrameRate::whole(25).unwrap()
    }

    fn frames(count: i64) -> Time {
        Time::from_ticks(rate().frame_duration().ticks() * count)
    }

    /// Щёлкает по полю, набирает `text` и нажимает клавишу. Курсор стоит на 100-м кадре.
    fn enter(text: &str, key: Key) -> Vec<TimecodeEntry> {
        let config = AppConfig::default();
        let entries = Vec::new();
        let mut window = Harness::new_ui_state(
            |ui, entries: &mut Vec<TimecodeEntry>| {
                entries.extend(show(ui, frames(100), rate(), &config));
            },
            entries,
        );
        let field = window.get_by_role(egui::accesskit::Role::TextInput);
        field.click();
        window.run();
        window.event(egui::Event::Text(text.to_owned()));
        window.run();
        window.key_press(key);
        window.run();
        assert_eq!(
            window
                .get_by_role(egui::accesskit::Role::TextInput)
                .value()
                .as_deref(),
            Some("00:00:04:00"),
            "после набора поле снова показывает позицию"
        );
        window.state().clone()
    }

    #[test]
    fn typing_replaces_the_shown_time_and_enter_goes_there() {
        for (text, frame) in [
            ("00:00:02:12", 62),
            ("2:12", 62),
            ("212", 62),
            ("75", 75),
            ("+10", 110),
            ("-1:00", 75),
            ("-90:00", 0),
        ] {
            let expected = vec![TimecodeEntry::GoTo(frames(frame))];
            assert_eq!(enter(text, Key::Enter), expected, "{text}");
        }
    }

    #[test]
    fn unreadable_time_is_reported_and_escape_goes_nowhere() {
        assert_eq!(enter("soon", Key::Enter), vec![TimecodeEntry::Unreadable]);
        assert_eq!(enter("2:12", Key::Escape), Vec::new());
    }
}
