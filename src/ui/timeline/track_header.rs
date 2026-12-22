//! Заголовок дорожки: что это за дорожка, её имя и кнопки, всё в одной строке.

use super::TimelineAction;
use super::toolbar::report_control_accessibility;
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::project::{Track, TrackKind, TrackState};
use crate::theme::shape::SMALL_RADIUS;
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection, focus_stroke};
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use egui::{Align, Label, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2};

const BUTTON_SIZE: Vec2 = Vec2::new(22.0, 24.0);
const ICON_SIZE: f32 = 13.0;
const SIDE_INSET: f32 = 10.0;
const NAME_SIZE: f32 = 11.5;

/// Рисует заголовок в `area` и собирает нажатия.
pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    track: &Track,
    area: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    if !area.is_positive() {
        return;
    }
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.set_clip_rect(row.clip_rect().intersect(area));
    row.spacing_mut().item_spacing.x = 0.0;
    row.add_space(SIDE_INSET);
    let silenced = match track.kind() {
        TrackKind::Audio => track.muted(),
        TrackKind::Video | TrackKind::Text => !track.visible(),
    };
    // Выключенная дорожка гаснет и в заголовке, а не только на клипах.
    let ink = if silenced {
        config.theme.text_disabled
    } else {
        config.theme.text_secondary
    };
    let (mark, _) = row.allocate_exact_size(Vec2::splat(ICON_SIZE), Sense::hover());
    let painter = row.painter();
    match track.kind() {
        TrackKind::Video => draw_timeline_icon(painter, mark, TimelineIconKind::Film, ink),
        TrackKind::Text => draw_timeline_icon(painter, mark, TimelineIconKind::TextTrack, ink),
        // Динамик уже занят кнопкой Mute в этой же строке.
        TrackKind::Audio => draw_icon(painter, mark, IconKind::Audio, ink),
    }
    row.add_space(8.0);
    row.with_layout(Layout::right_to_left(Align::Center), |end| {
        end.spacing_mut().item_spacing.x = 0.0;
        end.add_space(4.0);
        show_buttons(end, config, track, actions);
        end.with_layout(Layout::left_to_right(Align::Center), |rest| {
            let name = RichText::new(track.name()).size(NAME_SIZE).color(ink);
            rest.add(Label::new(name).truncate().selectable(false))
                .on_hover_text(track.name());
        });
    });
}

fn show_buttons(ui: &mut Ui, config: &AppConfig, track: &Track, actions: &mut Vec<TimelineAction>) {
    let mut request = |state: TrackState| {
        let track = track.id();
        actions.push(EditorAction::Command(EditorCommand::SetTrackState { track, state }).into());
    };
    if track.kind() == TrackKind::Audio {
        let sounding = Selection::of(!track.muted());
        let icon = TimelineIconKind::Volume;
        if header_button(ui, icon, sounding, "Mute / unmute track", config) {
            request(TrackState::Muted(!track.muted()));
        }
    } else {
        let visible = Selection::of(track.visible());
        let icon = TimelineIconKind::Eye;
        if header_button(ui, icon, visible, "Show / hide track", config) {
            request(TrackState::Visibility(!track.visible()));
        }
    }
    let locked = Selection::of(track.locked());
    let icon = TimelineIconKind::Lock;
    if header_button(ui, icon, locked, "Lock / unlock track", config) {
        request(TrackState::Lock(!track.locked()));
    }
}

/// Кнопка состояния дорожки. Включённая ярче, выключенная едва видна.
fn header_button(
    ui: &mut Ui,
    kind: TimelineIconKind,
    selection: Selection,
    tooltip: &str,
    config: &AppConfig,
) -> bool {
    let theme = &config.theme;
    let (rect, response) = ui.allocate_exact_size(BUTTON_SIZE, Sense::click());
    let state = ControlState::of(&response, selection, Availability::enabled());
    let painter = ui.painter_at(rect);
    let ink = if state.is_selected() || state.is_engaged() {
        ControlStyle::tool(theme).text(state)
    } else {
        theme.text_disabled
    };
    if state.is_engaged() {
        painter.rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    painter.rect_stroke(
        rect,
        SMALL_RADIUS,
        focus_stroke(theme, state, 1.5),
        egui::StrokeKind::Inside,
    );
    let square = Rect::from_center_size(rect.center(), Vec2::splat(ICON_SIZE));
    draw_timeline_icon(&painter, square, kind, ink);
    report_control_accessibility(&response, Availability::enabled(), tooltip);
    response.on_hover_text(tooltip).clicked()
}
