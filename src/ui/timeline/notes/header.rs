//! Заголовок сетки нот: раскрытие, имя и длина узора, тоника и лад, темп и размер, шаг, октава, сила выбранных нот.
use super::{Score, TimelineAction, command};
use crate::widgets::deed;
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        music::{Bpm, Key, SEMITONES, Scale},
        pattern::Note,
        project::{MusicEdit, NoteChange, NoteEdit, PatternEdit},
    },
    state::UiState,
    ui::{note_names::NAMES, notices, timeline::keyframes::paint_disclosure},
    widgets::{
        button::{quiet_list_button, toggle_button},
        control::{Availability, Selection},
        menu::menu_marked_row,
        name_field::{NameEdit, NameSpec, editable_name},
        number_field::{NumberEdit, NumberField, NumberFieldResponse, NumberSpec, NumberValue},
        overflow::overflow_bar,
        segmented::segmented,
    },
    workspace::NoteGrid,
};
use egui::{Align, Id, Layout, Popup, Pos2, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};
use sound::{Anchor, Beat, Meter, ProjectTime, TICKS_PER_SECOND};

const TITLE_WIDTH: f32 = 84.0;
const GRID_WIDTH: f32 = 170.0;
const FIELD_WIDTH: f32 = 84.0;
const PATTERN_NAME_WIDTH: f32 = 120.0;
const BEATS_WIDTH: f32 = 30.0;
/// Самый короткий и самый длинный круг, который набирают в поле: в тактах или секундах. Длиннее кладут программой.
const PATTERN_LENGTHS: std::ops::RangeInclusive<f64> = 0.01..=9999.0;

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
            if deed::leading(row, &["pattern.rename"], |row| {
                pattern_name(row, score, actions)
            }) {
                state.notify(notices::NAME_CHANGED_WHILE_TYPED);
            }
            deed::leading(row, &["music.set_key"], |row| key(row, score, actions));
            deed::leading(row, &["music.set_tempo"], |row| tempo(row, score, actions));
            deed::leading(row, &["music.set_meter"], |row| meter(row, score, actions));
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
                deed::leading(row, &["pattern.edit_notes"], |row| {
                    strength(row, state, score, actions)
                });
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

/// Имя узора, который открыт в сетке. Двойной щелчок переименовывает, в меню по правому щелчку ещё и длина круга.
/// `true` — набранное имя пришлось отбросить.
fn pattern_name(row: &mut Ui, score: &Score<'_>, actions: &mut Vec<TimelineAction>) -> bool {
    let Some(pattern) = score.document.patterns().get(score.pattern) else {
        return false;
    };
    let spec = NameSpec {
        id: Id::new(("pattern-name", score.pattern)),
        name: &pattern.name,
        label: "Pattern name",
        width: PATTERN_NAME_WIDTH,
    };
    let availability = score.availability();
    let renamed = editable_name(row, &spec, availability, score.config, |menu| {
        deed::leading(menu, &["pattern.set_length"], |menu| {
            pattern_length(menu, score, pattern.length, actions)
        });
    });
    match renamed {
        NameEdit::Renamed(name) => {
            actions.push(command(score.edit(PatternEdit::Rename(name))));
            false
        }
        NameEdit::Overtaken => true,
        NameEdit::Kept => false,
    }
}

/// Длина круга — в тактах. Круг, заданный программой в секундах, в секундах и правят.
fn pattern_length(
    menu: &mut Ui,
    score: &Score<'_>,
    length: Anchor,
    actions: &mut Vec<TimelineAction>,
) {
    let bar = score.document.music().meter().bar().places() as f64;
    let (value, suffix, one) = match length {
        Anchor::Beat(length) => (length.places() as f64 / bar, " bars", bar),
        Anchor::Time(length) => {
            let second = TICKS_PER_SECOND as f64;
            (length.ticks() as f64 / second, " s", second)
        }
    };
    let spec = NumberSpec::new("pattern-length", "Pattern length")
        .range(PATTERN_LENGTHS)
        .step(1.0)
        .decimals(2)
        .suffix(suffix)
        .width(FIELD_WIDTH);
    menu.horizontal(|line| {
        line.colored_label(score.config.theme.text_secondary, "Length");
        let field = NumberField::new(spec, NumberValue::Single(value), score.config);
        let field = field.show(line, Availability::enabled());
        let typed = typed_in(&field).map(|typed| {
            let units = (typed * one).round() as i64;
            let new_length = match length {
                Anchor::Beat(_) => Anchor::Beat(Beat::from_places(units)),
                Anchor::Time(_) => Anchor::Time(ProjectTime::from_ticks(units)),
            };
            score.edit(PatternEdit::SetLength(new_length))
        });
        one_gesture(&field, typed, actions);
    });
}

/// Размер такта, как его пишут: сколько долей и какая доля.
fn meter(row: &mut Ui, score: &Score<'_>, actions: &mut Vec<TimelineAction>) {
    let meter = score.document.music().meter();
    let spec = NumberSpec::new("meter-beats", "Beats in a bar")
        .range(1.0..=f64::from(u8::MAX))
        .width(BEATS_WIDTH);
    let value = NumberValue::Single(f64::from(meter.beats()));
    let field = NumberField::new(spec, value, score.config).show(row, Availability::enabled());
    let typed = typed_in(&field).and_then(|beats| Meter::new(beats as u8, meter.unit()));
    let edit = typed.map(|meter| EditorCommand::EditMusic(MusicEdit::Meter(meter)));
    one_gesture(&field, edit, actions);
    field
        .response
        .on_hover_text("Time signature: beats in a bar");
    let unit = quiet_list_button(row, &format!("/{}", meter.unit()), score.config)
        .on_hover_text("Time signature: which note is one beat");
    let mut chosen = None;
    Popup::menu(&unit).show(|menu| {
        for unit in Meter::UNITS {
            let is_own = unit == meter.unit();
            if menu_marked_row(menu, &format!("1/{unit}"), is_own, score.config).clicked() {
                chosen = Meter::new(meter.beats(), unit);
            }
        }
    });
    if let Some(chosen) = chosen.filter(|chosen| *chosen != meter) {
        actions.push(command(EditorCommand::EditMusic(MusicEdit::Meter(chosen))));
    }
}

/// Что набрали или натянули в поле в этом кадре.
fn typed_in(field: &NumberFieldResponse) -> Option<f64> {
    match field.edit {
        NumberEdit::Changed(typed) => Some(typed),
        NumberEdit::Unchanged => None,
    }
}

/// Перетаскивание числа — один жест и один шаг отмены, сколько бы кадров оно ни длилось.
fn one_gesture(
    field: &NumberFieldResponse,
    edit: Option<EditorCommand>,
    actions: &mut Vec<TimelineAction>,
) {
    if field.response.drag_started() {
        actions.push(EditorAction::BeginGesture.into());
    }
    if let Some(edit) = edit {
        actions.push(command(edit));
    }
    if field.response.drag_stopped() {
        actions.push(EditorAction::CommitGesture.into());
    }
}

/// Тоника и лад. Они у проекта: по ним играют все инструменты.
fn key(row: &mut Ui, score: &Score<'_>, actions: &mut Vec<TimelineAction>) {
    let key = score.document.music().key;
    let mut chosen = None;
    let tonic = quiet_list_button(row, NAMES[usize::from(key.tonic())], score.config)
        .on_hover_text("The note the scale starts from");
    let told = format!("Key note: {}", NAMES[usize::from(key.tonic())]);
    tonic.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &told));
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
    let told = format!("Scale: {label}");
    scale.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &told));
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
    let typed = typed_in(&field).and_then(Bpm::new);
    let edit = typed.map(|bpm| EditorCommand::EditMusic(MusicEdit::Tempo(bpm)));
    one_gesture(&field, edit, actions);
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
    row.colored_label(score.config.theme.text_secondary, "Strength");
    let field = NumberField::new(spec, value, score.config).show(row, score.availability());
    let edit = typed_in(&field).map(|typed| {
        let edits = selected.iter().map(|note| NoteEdit::Change {
            note: *note,
            change: NoteChange {
                strength: Some((typed / 100.0) as f32),
                ..NoteChange::default()
            },
        });
        score.edit(PatternEdit::Notes(edits.collect()))
    });
    one_gesture(&field, edit, actions);
}
