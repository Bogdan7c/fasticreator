//! Заголовок сетки нот: раскрытие, тоника и лад, темп, шаг, октава, сила выбранных нот.
use super::{LOCKED, Score, TimelineAction, command};
use crate::{
    editor::EditorCommand,
    model::{
        music::{Bpm, Key, SEMITONES, Scale},
        pattern::Note,
        project::{MusicEdit, NoteChange, NoteEdit, PatternEdit},
    },
    state::UiState,
    ui::{note_names::NAMES, timeline::keyframes::paint_disclosure},
    widgets::{
        button::{quiet_list_button, toggle_button},
        control::{Availability, Selection},
        menu::menu_marked_row,
        number_field::{NumberEdit, NumberField, NumberSpec, NumberValue},
        overflow::overflow_bar,
        segmented::segmented,
    },
    workspace::NoteGrid,
};
use egui::{Align, Layout, Popup, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

const TITLE_WIDTH: f32 = 84.0;
const GRID_WIDTH: f32 = 170.0;
const FIELD_WIDTH: f32 = 84.0;

pub(super) fn show(
    ui: &mut Ui,
    header: Rect,
    state: &mut UiState,
    score: &Score<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    title(ui, header, state, score);
    if !state.timeline.notes.choices.open {
        return;
    }
    let place = header
        .with_min_x(header.left() + TITLE_WIDTH)
        .shrink2(Vec2::new(4.0, 2.0));
    if !place.is_positive() {
        return;
    }
    let mut tools = ui.new_child(egui::UiBuilder::new().max_rect(place));
    tools.shrink_clip_rect(place);
    overflow_bar(&mut tools, "note-tools", place.size(), |row| {
        row.with_layout(Layout::left_to_right(Align::Center), |row| {
            row.spacing_mut().item_spacing.x = 8.0;
            key(row, score, actions);
            tempo(row, score, actions);
            let choices = &mut state.timeline.notes.choices;
            let size = Vec2::new(GRID_WIDTH, place.height());
            row.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |cell| {
                segmented(cell, &NoteGrid::CHOICES, &mut choices.grid, score.config);
            });
            let every = Selection::of(choices.every_note);
            let label = "All 12 notes";
            if toggle_button(row, label, every, score.config).clicked() {
                choices.every_note = !choices.every_note;
            }
            octave(row, state, score);
            if state.timeline.notes.selected().is_empty() {
                let hint = "Click to add, drag to make longer";
                row.colored_label(score.config.theme.text_secondary, hint);
            } else {
                strength(row, state, score, actions);
            }
        });
    });
}

/// Название с треугольником: щелчок сворачивает сетку до одной строки.
fn title(ui: &mut Ui, header: Rect, state: &mut UiState, score: &Score<'_>) {
    let theme = &score.config.theme;
    let toggle = header.with_max_x(header.left() + TITLE_WIDTH.min(header.width()));
    let id = ui.make_persistent_id("notes-toggle");
    let response = ui.interact(toggle, id, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Note grid"));
    let middle = toggle.center().y;
    let choices = &mut state.timeline.notes.choices;
    let at = Pos2::new(toggle.left() + 14.0, middle);
    paint_disclosure(ui.painter(), at, choices.open, theme.text_primary);
    ui.painter().text(
        Pos2::new(toggle.left() + 24.0, middle),
        egui::Align2::LEFT_CENTER,
        "Notes",
        egui::FontId::proportional(12.0),
        theme.text_primary,
    );
    if response
        .on_hover_text("Show or hide the note grid")
        .clicked()
    {
        choices.open = !choices.open;
    }
}

/// Тоника и лад. Они у проекта: по ним играют все инструменты.
fn key(row: &mut Ui, score: &Score<'_>, actions: &mut Vec<TimelineAction>) {
    let key = score.document.music().key;
    let mut chosen = None;
    let tonic = quiet_list_button(row, NAMES[usize::from(key.tonic())], score.config)
        .on_hover_text("The note the scale starts from");
    Popup::menu(&tonic).show(|menu| {
        for step in 0..SEMITONES {
            let is_own = step == key.tonic();
            let name = NAMES[usize::from(step)];
            if menu_marked_row(menu, name, is_own, score.config).clicked() {
                chosen = Key::new(step, key.scale);
            }
        }
    });
    let label = key.scale.ready().map_or("Own scale", |ready| ready.label);
    let scale = quiet_list_button(row, label, score.config)
        .on_hover_text("Which notes the grid offers. Notes already placed stay");
    Popup::menu(&scale).show(|menu| {
        for ready in Scale::READY {
            let is_own = ready.scale == key.scale;
            if menu_marked_row(menu, ready.label, is_own, score.config).clicked() {
                chosen = Key::new(key.tonic(), ready.scale);
            }
        }
    });
    if let Some(chosen) = chosen.filter(|chosen| *chosen != key) {
        actions.push(command(EditorCommand::EditMusic(MusicEdit::Key(chosen))));
    }
}

fn tempo(row: &mut Ui, score: &Score<'_>, actions: &mut Vec<TimelineAction>) {
    let bpm = score.document.music().bpm().value();
    let spec = NumberSpec::new("project-tempo", "Tempo")
        .range(Bpm::SLOWEST..=Bpm::FASTEST)
        .step(1.0)
        .decimals(2)
        .suffix(" BPM")
        .width(FIELD_WIDTH);
    let field = NumberField::new(spec, NumberValue::Single(bpm), score.config);
    let field = field.show(row, Availability::enabled());
    if let NumberEdit::Changed(typed) = field.edit
        && let Some(bpm) = Bpm::new(typed)
    {
        actions.push(command(EditorCommand::EditMusic(MusicEdit::Tempo(bpm))));
    }
    field
        .response
        .on_hover_text("Tempo of the project. Notes on the grid follow it, clips stay");
}

/// Кнопки листают сетку на октаву; то же делает колесо, строка за строкой.
fn octave(row: &mut Ui, state: &mut UiState, score: &Score<'_>) {
    let desk = &mut state.timeline.notes;
    let octave = f32::from(SEMITONES);
    for (label, hint, by) in [
        (
            "Oct −",
            "Octave down. The wheel turns the grid note by note",
            -octave,
        ),
        (
            "Oct +",
            "Octave up. The wheel turns the grid note by note",
            octave,
        ),
    ] {
        let button = toggle_button(row, label, Selection::Normal, score.config);
        if button.on_hover_text(hint).clicked()
            && let Some(lowest) = desk.lowest
        {
            desk.lowest = Some((lowest + by).clamp(Note::LOWEST, Note::HIGHEST));
        }
    }
}

/// Сила выбранных нот, в процентах от обычной.
fn strength(row: &mut Ui, state: &UiState, score: &Score<'_>, actions: &mut Vec<TimelineAction>) {
    let pattern = score.document.patterns().get(score.pattern);
    let selected = state.timeline.notes.selected();
    let known = selected.iter().filter_map(|id| pattern?.note(*id));
    let mut strengths = known.map(|(_, note)| f64::from(note.strength) * 100.0);
    let Some(first) = strengths.next() else {
        return;
    };
    let value = if strengths.all(|other| other == first) {
        NumberValue::Single(first)
    } else {
        NumberValue::Mixed
    };
    let strongest = f64::from(Note::STRONGEST) * 100.0;
    let spec = NumberSpec::new("note-strength", "Strength")
        .range(0.0..=strongest)
        .step(1.0)
        .suffix("%")
        .width(FIELD_WIDTH);
    let availability = if score.is_locked {
        Availability::disabled(LOCKED)
    } else {
        Availability::enabled()
    };
    row.colored_label(score.config.theme.text_secondary, "Strength");
    let field = NumberField::new(spec, value, score.config).show(row, availability);
    if let NumberEdit::Changed(typed) = field.edit {
        let edits = selected.iter().map(|note| NoteEdit::Change {
            note: *note,
            change: NoteChange {
                strength: Some((typed / 100.0) as f32),
                ..NoteChange::default()
            },
        });
        let edit = PatternEdit::Notes(edits.collect());
        actions.push(command(score.edit(edit)));
    }
}
