//! Сетка нот под дорожками: ноты выбранного инструмента в том же времени, что и монтаж.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `header` | Раскрытие, лад, темп, шаг сетки, сила выбранных нот |
//! | `rows` | Какие ноты показаны и на какой высоте |
//! | `plot` | Перевод между экраном и нотами, прилипание к сетке |
//! | `hand` | Поставить, выбрать, подвинуть, вытянуть и убрать ноту |
//! | `paint` | Рисование сетки, нот и того, что происходит в кадре |
//!
//! Показаны ноты там, где они звучат: по кругу, с другой скоростью и задом наперёд. Правка уходит командой, сама панель
//! документ не меняет.
mod hand;
mod header;
mod paint;
mod plot;
mod rows;

use super::TimelineAction;
use crate::widgets::clicks::Clicks as _;
use crate::widgets::deed;
use crate::{
    config::AppConfig,
    editor::{EditorAction, EditorCommand},
    model::{
        ids::PatternId,
        knowledge::KnownProject,
        project::{Clip, PatternEdit, Project},
    },
    state::{UiState, last_choice::LastChoice},
    timeline::{layout::TimelineFrame, note_rows::step_from, view::TimelineView},
    widgets::control::Availability,
};
use egui::{CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use plot::Plot;
use rows::Rows;

const HEADER_HEIGHT: f32 = 32.0;
/// Полоска у верхнего края, за которую тянут высоту сетки.
const GRIP: f32 = 5.0;

const LOCKED: &str = "This track is locked.";

/// Клип, чьи ноты показать: он выбран один и играет паттерн.
fn shown_clip<'a>(state: &UiState, document: &'a Project) -> Option<(&'a Clip, PatternId)> {
    let clip = document.sole_subject(state.selection().clips())?;
    let (pattern, _) = clip.performance()?.pattern()?;
    document
        .patterns()
        .get(pattern)
        .is_some()
        .then_some((clip, pattern))
}

/// Сколько места занимает панель. Без инструмента её нет вовсе: тому, кто музыку не пишет, она не попадётся.
pub(super) fn area_height(state: &UiState, config: &AppConfig, document: &Project) -> f32 {
    if shown_clip(state, document).is_none() {
        return 0.0;
    }
    let layout = &config.layout.notes;
    let choices = &state.timeline.notes.choices;
    if !choices.open {
        return HEADER_HEIGHT;
    }
    let height = choices.height.filter(|height| height.is_finite());
    HEADER_HEIGHT + height.unwrap_or(layout.height).max(layout.least_height)
}

/// То, что знают все части панели. Прав менять документ здесь нет.
struct Score<'a> {
    document: &'a KnownProject<'a>,
    clip: &'a Clip,
    pattern: PatternId,
    /// Ноты на закрытой дорожке можно выбрать, но не менять.
    is_locked: bool,
    config: &'a AppConfig,
}

impl Score<'_> {
    /// Можно ли менять узор: на закрытой дорожке его только смотрят.
    fn availability(&self) -> Availability {
        match self.is_locked {
            true => Availability::disabled(LOCKED),
            false => Availability::enabled(),
        }
    }

    fn edit(&self, edit: PatternEdit) -> EditorCommand {
        EditorCommand::EditPattern {
            pattern: self.pattern,
            edit,
        }
    }

    /// Высоты нот, которые уже стоят: их строки видны всегда.
    fn taken(&self) -> Vec<i32> {
        let pattern = self.document.patterns().get(self.pattern);
        let notes = pattern.into_iter().flat_map(|pattern| pattern.notes());
        notes
            .map(|(_, _, note)| note.pitch.round() as i32)
            .collect()
    }
}

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    (frame, view): (TimelineFrame, TimelineView),
    state: &mut UiState,
    config: &AppConfig,
    document: &KnownProject<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let Some((clip, pattern)) = shown_clip(state, document).filter(|_| area.is_positive()) else {
        state.timeline.notes.close();
        return;
    };
    state.timeline.notes.show(clip.id());
    let mut tracks = document.tracks().iter();
    let score = Score {
        document,
        clip,
        pattern,
        is_locked: tracks.any(|track| track.locked() && track.clip(clip.id()).is_some()),
        config,
    };
    if let Some(known) = document.patterns().get(pattern) {
        let is_known = |note| known.note(note).is_some();
        state.timeline.notes.keep_known(is_known);
    }
    let theme = &config.theme;
    let header = Rect::from_min_size(area.min, Vec2::new(area.width(), HEADER_HEIGHT));
    ui.painter().rect_filled(header, 0.0, theme.panel_bg);
    let edge = Stroke::new(1.0, theme.border_control);
    ui.painter().hline(area.x_range(), header.top(), edge);
    let whom = protocol::ObjectId::Pattern(pattern.value());
    deed::about(ui, [&whom], |ui| {
        header::show(ui, header, state, &score, actions)
    });
    let body = Rect::from_min_max(Pos2::new(area.min.x, header.max.y), area.max);
    // Свёрнутую сетку и ту, которой не хватило высоты, не рисуют.
    if !state.timeline.notes.choices.open || body.height() < config.layout.notes.row {
        return;
    }
    state.see(LastChoice::Notes);
    ui.painter().rect_filled(body, 0.0, theme.lane_bg);
    let music = document.music();
    let desk = &mut state.timeline.notes;
    let grid = (music.key, desk.choices.every_note);
    let taken = score.taken();
    let port = clip
        .performance()
        .and_then(|own| own.found()?.node()?.notes());
    let octave = port.map_or(0, |port| port.octave);
    let lowest = *desk
        .lowest
        .get_or_insert_with(|| rows::usual_lowest(music.key, &taken, octave));
    let place = body.with_min_x(frame.clips_x().min);
    let rows = Rows::new(place, config.layout.notes.row, grid, &taken, lowest);
    let Some(placing) = document.placing(clip) else {
        return;
    };
    let plot = Plot {
        placing,
        grid: desk.choices.grid,
        rows,
        area: place,
        clip: clip.timeline(),
        frame,
        view,
    };
    scroll(ui, body, state, &score, &plot, &taken);
    paint::rows(ui, body, &plot, &score);
    paint::beats(ui, &plot, &score);
    paint::events(ui, &plot, &score);
    deed::about(ui, [whom], |ui| {
        hand::show(ui, state, &score, &plot, &taken, actions)
    });
    paint::playhead(ui, &plot, state.player.playhead(), theme);
    grip(ui, area, state, config);
}

/// Колесо над сеткой листает ноты. С Ctrl и Shift оно, как и над дорожками, меняет масштаб и время.
fn scroll(
    ui: &Ui,
    body: Rect,
    state: &mut UiState,
    score: &Score<'_>,
    plot: &Plot<'_>,
    taken: &[i32],
) {
    if !ui.rect_contains_pointer(body) {
        return;
    }
    let (turned, is_other) = ui.input(|input| {
        let modifiers = input.modifiers;
        (
            input.smooth_scroll_delta().y,
            modifiers.command || modifiers.shift,
        )
    });
    if is_other || turned == 0.0 {
        return;
    }
    let desk = &mut state.timeline.notes;
    desk.rolled += turned / score.config.layout.notes.row;
    let steps = desk.rolled.trunc();
    if steps != 0.0 {
        desk.rolled -= steps;
        let grid = (score.document.music().key, desk.choices.every_note);
        let from = plot.rows.lowest() as f32;
        desk.lowest = Some(step_from(grid, taken, from, steps as i32));
    }
}

/// Верхний край панели: за него тянут высоту, двойной щелчок возвращает обычную.
fn grip(ui: &Ui, area: Rect, state: &mut UiState, config: &AppConfig) {
    let place = Rect::from_center_size(area.center_top(), Vec2::new(area.width(), GRIP));
    let id = ui.make_persistent_id("notes-height");
    let response = ui
        .interact(place, id, Sense::click_and_drag())
        .on_hover_cursor(CursorIcon::ResizeVertical);
    if response.hovered() || response.dragged() {
        let line = Stroke::new(1.0, config.theme.accent);
        ui.painter().hline(area.x_range(), area.top(), line);
    }
    let choices = &mut state.timeline.notes.choices;
    if response.was_double_clicked() {
        choices.height = None;
    } else if response.dragged()
        && let Some(pointer) = response.interact_pointer_pos()
    {
        let least = config.layout.notes.least_height;
        choices.height = Some((area.bottom() - pointer.y - HEADER_HEIGHT).max(least));
    }
}

fn command(command: EditorCommand) -> TimelineAction {
    EditorAction::Command(command).into()
}
