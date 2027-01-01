//! Счётчик титра: число в тексте бежит к написанному. Строка видна, только если в тексте есть число.
use super::rows::TitleRows;
use crate::widgets::deed;
use crate::{
    editor::EditorCommand,
    model::{
        keyframe::KeyframeParameter,
        project::{Clip, ClipContent},
        text::{TextCounter, TextEdit, TextParameter, can_count},
        time::Time,
    },
    ui::inspector::{rows::label_column, sections::SWITCH_INSET},
    widgets::{
        chrome::toggle_switch_with,
        control::Selection,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
    },
};
use egui::Ui;

const LABEL: &str = "Count up";
const FROM: &str = "From";
/// Дальше `f64` теряет единицы, и счёт пошёл бы рывками.
const MOST_FROM: f64 = 1e15;
const FROM_DECIMALS: u8 = 2;
const FROM_WIDTH: f32 = 110.0;

/// `length` — сколько бежит число, которому только что включили счёт.
pub(super) fn show(ui: &mut Ui, rows: &mut TitleRows<'_, '_>, length: Time) {
    let has_number = |clip: &Clip| match clip.content() {
        ClipContent::Text { text } => can_count(text),
        _ => false,
    };
    // Части слов счётчик не касается, а субтитры говорят словами.
    let is_offered = rows.part.is_none()
        && rows
            .selection
            .clips()
            .all(|clip| has_number(clip) && !clip.is_caption());
    if !is_offered {
        return;
    }
    let shown = rows.selection.title_style(|style| style.counter.enabled);
    let is_on = shown.single().copied().unwrap_or(false);
    ui.horizontal(|row| {
        label_column(row, LABEL, rows.config);
        row.add_space(SWITCH_INSET);
        let state = Selection::of(is_on);
        let switch = deed::leading(
            row,
            rows.led(&["title.count_from", "key.set", "key.delete"]),
            |row| toggle_switch_with(row, state, LABEL, rows.availability, rows.config),
        )
        .on_hover_text("The number in the text runs to what is written");
        if switch.clicked() {
            let command = if is_on {
                switched_off(rows)
            } else {
                switched_on(rows, length)
            };
            rows.edits.commands.extend(command);
        }
    });
    if is_on {
        deed::leading(ui, rows.led(&["title.count_from"]), |ui| from_row(ui, rows));
        rows.knob(ui, TextParameter::Counted, "Counted");
    }
}

/// Ставит число на бег: два ключа от начала клипа. Дальше их двигают, как любые другие.
fn switched_on(rows: &TitleRows<'_, '_>, length: Time) -> Option<EditorCommand> {
    let commands = rows.selection.clips().flat_map(|clip| {
        let from = clip
            .text_presentation()
            .map_or(TextCounter::default(), |text| text.style().counter)
            .from;
        let edit = EditorCommand::EditClipText {
            clip: clip.id(),
            edit: TextEdit::Count(Some(from)),
        };
        // В коротком клипе число успевает добежать к его середине.
        let half = Time::from_ticks(clip.duration().ticks() / 2);
        let key = |at: Time, value: f32| EditorCommand::SetClipKeyframe {
            clip: clip.id(),
            parameter: KeyframeParameter::Text(TextParameter::Counted),
            at,
            value: value.into(),
        };
        [edit, key(Time::ZERO, 0.0), key(length.min(half), 100.0)]
    });
    Some(EditorCommand::Group(commands.collect()))
}

/// Выключенный счётчик ключей не оставляет: включённый снова начнёт с чистого листа.
fn switched_off(rows: &TitleRows<'_, '_>) -> Option<EditorCommand> {
    let parameter = KeyframeParameter::Text(TextParameter::Counted);
    let commands = rows.selection.clips().flat_map(|clip| {
        let track = clip
            .text_presentation()
            .and_then(|text| text.keyframes().track(TextParameter::Counted));
        let keys = track.map_or(&[][..], |track| track.keys()).iter();
        let clip = clip.id();
        let mut commands: Vec<_> = keys
            .map(|key| EditorCommand::DeleteClipKeyframe {
                clip,
                parameter,
                at: key.at,
            })
            .collect();
        let edit = TextEdit::Count(None);
        commands.push(EditorCommand::EditClipText { clip, edit });
        commands
    });
    Some(EditorCommand::Group(commands.collect()))
}

/// С какого числа начинают. Число может быть любым, поэтому здесь поле без ползунка.
fn from_row(ui: &mut Ui, rows: &mut TitleRows<'_, '_>) {
    let shown = rows.selection.title_style(|style| style.counter.from);
    let value = shown
        .single()
        .map_or(NumberValue::Mixed, |from| NumberValue::Single(*from));
    let mut typed = None;
    ui.horizontal(|row| {
        label_column(row, FROM, rows.config);
        // В узком инспекторе поле уже обычного, но строку не распирает.
        let width = row.available_width().min(FROM_WIDTH);
        let spec = NumberSpec::new("count-from", FROM)
            .range(-MOST_FROM..=MOST_FROM)
            .decimals(FROM_DECIMALS)
            .width(width);
        let field = NumberField::new(spec, value, rows.config).show(row, rows.availability);
        rows.edits.drag.follow(&field.response);
        if let NumberEdit::Changed(value) = field.edit {
            typed = Some(value);
        }
    });
    if let Some(from) = typed {
        rows.apply(TextEdit::Count(Some(from)));
    }
}
