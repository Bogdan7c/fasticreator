//! Заголовок дорожки: что это за дорожка, её имя и кнопки, всё в одной строке.

use super::TimelineAction;
use super::clips::ClipsContext;
use super::groups;
use super::toolbar::report_control_accessibility;
use super::track_role;
use super::track_sound::{FaderPlace, SoundDocuments, letter_button, show_volume, sound_name};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::project::{Track, TrackKind, TrackState};
use crate::model::volume_scale::volume_text;
use crate::state::{UiState, sound_drag::FaderTarget};
use crate::theme::fonts;
use crate::theme::shape::{SMALL_ICON, SMALL_RADIUS};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection, focus_stroke};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::fader::FaderAxis;
use crate::widgets::icons::{IconKind, draw_icon};
use crate::widgets::level_meter::follow_level;
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use egui::{Align, Align2, Id, Label, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2};

const BUTTON_SIZE: Vec2 = Vec2::new(22.0, 24.0);
const SIDE_INSET: f32 = 10.0;
const NAME_SIZE: f32 = 11.5;
const NAME_GAP: f32 = 7.0;

/// Во второй строке звуковой дорожки: соло, ползунок с уровнем внутри него и число.
const SOUND_ROW: f32 = 24.0;
const SOUND_ROW_BOTTOM: f32 = 6.0;
const SOLO_SIZE: Vec2 = Vec2::new(18.0, 16.0);
const VALUE_WIDTH: f32 = 30.0;
const VALUE_SIZE: f32 = 9.5;
/// На сколько правее стоит заголовок дорожки, которая лежит в группе.
const GROUP_INSET: f32 = 10.0;
/// Глубже заголовок не сдвигается: имени не осталось бы места.
const DEEPEST_INSET: usize = 3;
const SOUND_GAP: f32 = 5.0;

/// Рисует заголовок в `area` и собирает нажатия.
pub(super) fn show(
    ui: &mut Ui,
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    track: &Track,
    area: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    if !area.is_positive() {
        return;
    }
    let silenced = match track.kind() {
        TrackKind::Audio => !ctx.document.shapes_sound(track, ctx.document.tracks()),
        TrackKind::Video | TrackKind::Text => !track.visible(),
    };
    let mut names = area;
    // Дорожка слоёв эффектов низкая и сама не звучит: сводить на ней нечего.
    if track.kind() == TrackKind::Audio && !track.is_narrow() {
        let mut sound = area;
        sound.max.y -= SOUND_ROW_BOTTOM;
        sound.min.y = sound.max.y - SOUND_ROW;
        names.max.y = sound.min.y;
        // Середина имени чуть выше середины остатка: строки не слипаются.
        names.min.y += SOUND_ROW_BOTTOM - 2.0;
        show_sound(ui, ctx, state, track, sound, actions);
    }
    show_name_row(ui, ctx, track, (names, silenced), actions);
}

fn show_sound(
    ui: &Ui,
    ctx: &ClipsContext<'_>,
    state: &mut UiState,
    track: &Track,
    area: Rect,
    actions: &mut Vec<TimelineAction>,
) {
    let (config, name) = (ctx.config, sound_name(ctx.document, track));
    let middle = area.center().y;
    let left = area.left() + SIDE_INSET - 2.0;
    let solo = Rect::from_min_size(egui::pos2(left, middle - SOLO_SIZE.y / 2.0), SOLO_SIZE);
    let is_solo = track.mix().solo;
    let id = Id::new(("track_solo", track.id()));
    let tooltip = format!("Solo {name}");
    let solo_button = letter_button(
        ui,
        (solo, id),
        "S",
        Selection::of(is_solo),
        &tooltip,
        config,
    );
    if solo_button.leads_to(&["track.set_solo"]).clicked() {
        let state = TrackState::Solo(!is_solo);
        let track = track.id();
        actions.push(EditorAction::Command(EditorCommand::SetTrackState { track, state }).into());
    }
    let right = area.right() - SIDE_INSET / 2.0;
    let fader = Rect::from_x_y_ranges(
        solo.right() + SOUND_GAP..=right - VALUE_WIDTH - SOUND_GAP / 2.0,
        area.y_range(),
    );
    let peaks = state.player.levels().track(track.id());
    let meter = Id::new(("track_level", track.id()));
    let place = FaderPlace {
        rect: fader,
        axis: FaderAxis::Horizontal,
        salt: "track_volume",
        label: &format!("{name} volume"),
        level: Some(follow_level(ui.ctx(), meter, peaks)),
    };
    let documents = sound_documents(ctx);
    let target = FaderTarget::Volume(track.id());
    let hand = &mut state.timeline.sound_hand;
    show_volume(ui, hand, documents, target, &place, config, actions);
    ui.painter().text(
        egui::pos2(right, middle),
        Align2::RIGHT_CENTER,
        volume_text(track.mix().volume),
        fonts::digits(VALUE_SIZE),
        config.theme.text_secondary,
    );
}

fn sound_documents<'a>(ctx: &ClipsContext<'a>) -> SoundDocuments<'a> {
    SoundDocuments {
        shown: ctx.document,
        before_drag: ctx.before_drag,
        visuals: ctx.visuals,
    }
}

fn show_name_row(
    ui: &mut Ui,
    ctx: &ClipsContext<'_>,
    track: &Track,
    (area, silenced): (Rect, bool),
    actions: &mut Vec<TimelineAction>,
) {
    let config = ctx.config;
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.set_clip_rect(row.clip_rect().intersect(area));
    row.spacing_mut().item_spacing.x = 0.0;
    // Дорожки того, что внутри группы, стоят правее её самой.
    let depth = groups::depth_of(ctx.document, track).min(DEEPEST_INSET);
    row.add_space(SIDE_INSET + GROUP_INSET * depth as f32);
    // Выключенная дорожка гаснет и в заголовке, а не только на клипах.
    let ink = if silenced {
        config.theme.text_disabled
    } else {
        config.theme.text_secondary
    };
    let (mark, _) = row.allocate_exact_size(Vec2::splat(SMALL_ICON), Sense::hover());
    let painter = row.painter();
    match track.kind() {
        TrackKind::Video => draw_timeline_icon(painter, mark, TimelineIconKind::Film, ink),
        TrackKind::Text => draw_timeline_icon(painter, mark, TimelineIconKind::TextTrack, ink),
        // Слои эффектов не говорят и не играют: выбирать им нечего.
        TrackKind::Audio if track.is_narrow() => draw_icon(painter, mark, IconKind::Audio, ink),
        TrackKind::Audio => {
            let place = (mark, "track_role");
            track_role::show(
                &row,
                place,
                sound_documents(ctx),
                (track, ink),
                config,
                actions,
            );
        }
    }
    row.add_space(NAME_GAP);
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
        if deed::leading(ui, &["track.set_muted"], |ui| {
            header_button(ui, icon, sounding, "Mute / unmute track", config)
        }) {
            request(TrackState::Muted(!track.muted()));
        }
    } else {
        let visible = Selection::of(track.visible());
        let icon = TimelineIconKind::Eye;
        if deed::leading(ui, &["track.set_visible"], |ui| {
            header_button(ui, icon, visible, "Show / hide track", config)
        }) {
            request(TrackState::Visibility(!track.visible()));
        }
    }
    let locked = Selection::of(track.locked());
    let icon = if track.locked() {
        TimelineIconKind::Lock
    } else {
        TimelineIconKind::Unlock
    };
    if deed::leading(ui, &["track.set_locked"], |ui| {
        header_button(ui, icon, locked, "Lock / unlock track", config)
    }) {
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
    // Кнопка нарисована значком: без имени её не найдут ни экранный диктор, ни проверка щелчком.
    report_control_accessibility(&response, Availability::enabled(), tooltip);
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
    let square = Rect::from_center_size(rect.center(), Vec2::splat(SMALL_ICON));
    draw_timeline_icon(&painter, square, kind, ink);
    report_control_accessibility(&response, Availability::enabled(), tooltip);
    response.on_hover_text(tooltip).clicked()
}
