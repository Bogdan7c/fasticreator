//! Рука на нотах: щелчок ставит ноту, протяжка вытягивает её, взятая едет, за правый край меняют длину.
//!
//! Каждый кадр жеста считается от нажатия, а в истории остаётся одним шагом.
use super::{Score, TimelineAction, command, paint, plot::Plot};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    editor::EditorAction,
    model::{
        ids::NoteId,
        pattern::Note,
        project::{NoteChange, NoteEdit, PatternEdit, PlayedNote},
    },
    state::{UiState, note_desk::NoteHand},
    timeline::note_rows::step_from,
    ui::note_names::name_of,
    widgets::{hand::hand_modifiers, menu::menu_row},
};
use egui::{
    CursorIcon, Id, Pos2, Rangef, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    WidgetType,
};

/// Уже этого ноту не взять: короткая рисуется такой же, но чуть шире.
const NARROWEST: f32 = 4.0;
/// Прозрачность рамки выделения: ноты под ней видны.
const FRAME_FILL: f32 = 0.15;

pub(super) fn show(
    ui: &mut Ui,
    state: &mut UiState,
    score: &Score<'_>,
    plot: &Plot<'_>,
    taken: &[i32],
    actions: &mut Vec<TimelineAction>,
) {
    let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(plot.area));
    panel.shrink_clip_rect(plot.area);
    let ui = &mut panel;
    let empty = ui.interact(
        plot.area,
        ui.make_persistent_id("note-grid"),
        Sense::click_and_drag(),
    );
    empty.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Draw notes here"));
    let empty = empty.leads_to(&["pattern.edit_notes"]);
    let known = score.document.patterns().get(score.pattern);
    let mut places = Vec::new();
    for played in plot.placing.played() {
        let Some((_, note)) = known.and_then(|pattern| pattern.note(played.note)) else {
            continue;
        };
        let x = Rangef::new(
            plot.x_of(played.timeline.start()),
            plot.x_of(played.timeline.end()),
        );
        if x.max < plot.area.left() || x.min > plot.area.right() {
            continue;
        }
        let Some(y) = plot.rows.span_of(note.pitch) else {
            continue;
        };
        let x = Rangef::new(x.min, x.max.max(x.min + NARROWEST));
        let place = Rect::from_x_y_ranges(x, y.shrink(1.0));
        places.push((played.note, place));
        let desk = &state.timeline.notes;
        paint::note(
            ui.painter(),
            place,
            note,
            desk.is_selected(played.note),
            &score.config.theme,
        );
        take_note(ui, state, score, plot, (&played, note, place), actions);
    }
    if frame_notes(&empty, ui, state, score, &places) {
        return;
    }
    if !score.is_locked {
        draw(&empty, ui, state, score, plot, actions);
        follow(ui, state, score, plot, taken, actions);
    } else if empty.clicked() {
        state.notify(super::LOCKED);
    }
}

/// Рамка выделения: с Shift или Ctrl протяжка по пустому месту не рисует, а выбирает. `true` — рамка в руке.
fn frame_notes(
    empty: &Response,
    ui: &Ui,
    state: &mut UiState,
    score: &Score<'_>,
    places: &[(NoteId, Rect)],
) -> bool {
    let desk = &mut state.timeline.notes;
    let (pressed, now, adds) = ui.input(|input| {
        let modifiers = hand_modifiers(input);
        let adds = modifiers.shift || modifiers.command;
        (
            input.pointer.press_origin(),
            input.pointer.latest_pos(),
            adds,
        )
    });
    if empty.drag_started() && adds {
        desk.framed_from = pressed;
    }
    let Some((from, to)) = desk.framed_from.zip(now) else {
        return false;
    };
    let frame = Rect::from_two_pos(from, to);
    let touched = places.iter().filter(|(_, place)| place.intersects(frame));
    let mut touched: Vec<NoteId> = touched.map(|(note, _)| *note).collect();
    // Нота, которую паттерн повторяет по кругу, на сетке стоит не раз.
    touched.sort_unstable();
    touched.dedup();
    state.choose_notes(touched);
    let accent = score.config.theme.accent;
    let edge = Stroke::new(1.0, accent);
    let painter = ui.painter();
    painter.rect(
        frame,
        0.0,
        accent.gamma_multiply(FRAME_FILL),
        edge,
        StrokeKind::Inside,
    );
    if !empty.dragged() {
        state.timeline.notes.framed_from = None;
    }
    true
}

/// Выбор ноты, начало переноса и её меню.
fn take_note(
    ui: &mut Ui,
    state: &mut UiState,
    score: &Score<'_>,
    plot: &Plot<'_>,
    (played, note, place): (&PlayedNote, &Note, Rect),
    actions: &mut Vec<TimelineAction>,
) {
    let id = Id::new(("note", played.note, played.round));
    let body = ui.interact(place, id, Sense::click_and_drag());
    body.widget_info(|| {
        let name = name_of(note.pitch.round() as i32, score.document.music().key);
        WidgetInfo::labeled(WidgetType::Button, true, format!("Note {name}"))
    });
    let body = body
        .leads_to(&["pattern.edit_notes"])
        .about([protocol::ObjectId::Note(played.note.value())]);
    // Край берут только у ноты, у которой есть и середина.
    let edge = score.config.layout.notes.edge.min(place.width() / 3.0);
    let edge = place.with_min_x(place.right() - edge);
    let end = ui
        .interact(edge, id.with("end"), Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeHorizontal);
    let adds = ui.input(|input| {
        let modifiers = hand_modifiers(input);
        modifiers.shift || modifiers.command
    });
    if body.clicked() || end.clicked() {
        if adds {
            state.toggle_note(played.note);
        } else {
            state.choose_notes(vec![played.note]);
        }
    }
    let is_taken = body.drag_started() || end.drag_started();
    if body.secondary_clicked() || is_taken {
        if state.timeline.notes.is_selected(played.note) {
            state.return_to_notes();
        } else {
            state.choose_notes(vec![played.note]);
        }
    }
    let desk = &mut state.timeline.notes;
    if is_taken
        && !score.is_locked
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
    {
        let held = held_notes(desk.selected(), score);
        let pressed_at = plot.time_at(pressed.x);
        let round = played.round;
        desk.hand = Some(if end.drag_started() {
            NoteHand::Stretching {
                round,
                grabbed: played.note,
                held,
                pressed_at,
            }
        } else {
            NoteHand::Moving {
                round,
                grabbed: played.note,
                held,
                pressed_at,
                pressed_pitch: plot.rows.pitch_at(pressed.y),
            }
        });
        actions.push(EditorAction::BeginGesture.into());
    }
    let config = score.config;
    body.context_menu(|menu| {
        let label = match state.timeline.notes.selected().len() {
            0 | 1 => "Delete note",
            _ => "Delete selected notes",
        };
        let chosen = state.timeline.notes.selected().iter();
        let chosen = chosen.map(|note| protocol::ObjectId::Note(note.value()));
        if menu_row(menu, label, config)
            .leads_to(&["pattern.edit_notes"])
            .about(chosen)
            .clicked()
        {
            actions.push(command(score.edit(removing(state))));
        }
    });
}

/// Правка, которая убирает выбранные ноты.
fn removing(state: &UiState) -> PatternEdit {
    let selected = state.timeline.notes.selected().iter();
    PatternEdit::Notes(selected.map(|note| NoteEdit::Remove(*note)).collect())
}

fn held_notes(selected: &[NoteId], score: &Score<'_>) -> Vec<(NoteId, Note)> {
    let pattern = score.document.patterns().get(score.pattern);
    let notes = selected.iter().filter_map(|id| {
        let (_, note) = pattern?.note(*id)?;
        Some((*id, note.clone()))
    });
    notes.collect()
}

/// Новая нота на пустом месте: щелчок ставит её в клетку, протяжка ведёт длину.
fn draw(
    empty: &Response,
    ui: &Ui,
    state: &mut UiState,
    score: &Score<'_>,
    plot: &Plot<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let note_at = |at: Pos2| {
        let pitch = plot.rows.pitch_at(at.y) as f32;
        plot.new_note(plot.time_at(at.x), pitch)
    };
    let add = |note: Note| {
        PatternEdit::Notes(vec![NoteEdit::Add {
            instrument: score.clip.performance().map(|own| own.instrument()),
            note,
        }])
    };
    if empty.clicked()
        && let Some(at) = empty.interact_pointer_pos()
    {
        // Первый щелчок мимо выбранных нот только снимает выбор: иначе он оставлял бы лишнюю. А за поставленной ставят следующую.
        if state.timeline.notes.places_by_click() {
            actions.extend(note_at(at).map(|(_, note)| command(score.edit(add(note)))));
        }
        state.leave_notes();
    }
    if empty.drag_started()
        && let Some(pressed) = ui.input(|input| input.pointer.press_origin())
        && let Some((round, note)) = note_at(pressed)
    {
        state.leave_notes();
        state.timeline.notes.hand = Some(NoteHand::Drawing { note, round });
        actions.push(EditorAction::BeginGesture.into());
    }
}

/// Ведёт то, что в руке, и отпускает вместе с кнопкой.
fn follow(
    ui: &Ui,
    state: &mut UiState,
    score: &Score<'_>,
    plot: &Plot<'_>,
    taken: &[i32],
    actions: &mut Vec<TimelineAction>,
) {
    let desk = &mut state.timeline.notes;
    let Some(hand) = &desk.hand else { return };
    let (pointer, is_down) =
        ui.input(|input| (input.pointer.latest_pos(), input.pointer.any_down()));
    if let Some(pointer) = pointer {
        let grid = (score.document.music().key, desk.choices.every_note);
        let edits = led(
            hand,
            pointer,
            plot,
            |pitch, steps| step_from(grid, taken, pitch, steps),
            score,
        );
        let preview = score.edit(PatternEdit::Notes(edits));
        actions.push(EditorAction::Preview(preview).into());
    }
    if !is_down {
        desk.hand = None;
        actions.push(EditorAction::CommitGesture.into());
    }
}

/// Правки нот под рукой, которая стоит в `pointer`.
fn led(
    hand: &NoteHand,
    pointer: Pos2,
    plot: &Plot<'_>,
    stepped: impl Fn(f32, i32) -> f32,
    score: &Score<'_>,
) -> Vec<NoteEdit> {
    let now = plot.time_at(pointer.x);
    let change = |note: NoteId, change| NoteEdit::Change { note, change };
    let edge_of = |held: &[(NoteId, Note)], grabbed: NoteId, edge: fn(&Note) -> sound::Anchor| {
        let mut notes = held.iter();
        notes
            .find(|(id, _)| *id == grabbed)
            .map(|(_, note)| edge(note))
    };
    match hand {
        NoteHand::Drawing { note, round } => vec![NoteEdit::Add {
            instrument: score.clip.performance().map(|own| own.instrument()),
            note: plot.drawn_to(note, *round, now),
        }],
        NoteHand::Moving {
            round,
            grabbed,
            held,
            pressed_at,
            pressed_pitch,
        } => {
            let Some(from) = edge_of(held, *grabbed, |note| note.from) else {
                return Vec::new();
            };
            let starts = held.iter().map(|(_, note)| note.from);
            let shift = plot.shift(*round, from, (*pressed_at, now), starts);
            let steps = plot.rows.steps_between(*pressed_pitch, pointer.y);
            let moved = held.iter().map(|(id, note)| {
                let (from, to) = Plot::moved(note, shift);
                change(
                    *id,
                    NoteChange {
                        from: Some(from),
                        to: Some(to),
                        pitch: Some(stepped(note.pitch, steps)),
                        ..NoteChange::default()
                    },
                )
            });
            moved.collect()
        }
        NoteHand::Stretching {
            round,
            grabbed,
            held,
            pressed_at,
        } => {
            let Some(to) = edge_of(held, *grabbed, |note| note.to) else {
                return Vec::new();
            };
            let shift = plot.shift(*round, to, (*pressed_at, now), std::iter::empty());
            let stretched = held.iter().map(|(id, note)| {
                change(
                    *id,
                    NoteChange {
                        to: Some(plot.stretched(note, shift)),
                        ..NoteChange::default()
                    },
                )
            });
            stretched.collect()
        }
    }
}
