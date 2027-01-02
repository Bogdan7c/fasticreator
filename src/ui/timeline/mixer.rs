//! Микшер справа от дорожек: полоса каждой звуковой дорожки и общий выход.
//!
//! Спрятан, пока его не позовут кнопкой: для простого монтажа хватает ползунка в заголовке.
use super::track_sound::{
    FaderPlace, SoundDocuments, letter_button, show_balance, show_volume, sound_name,
    volume_command,
};
use super::{TimelineAction, track_role};
use crate::config::AppConfig;
use crate::editor::{EditorAction, EditorCommand};
use crate::model::{
    ids::TrackId,
    project::{Project, Track, TrackKind, TrackState},
    settings::SettingsEdit,
    sound_mix::Volume,
    volume_scale::{share_of_db, volume_text},
};
use crate::state::{UiState, sound_drag::FaderTarget};
use crate::theme::fonts;
use crate::theme::shape::{SMALL_RADIUS, TOOL_ICON};
use crate::widgets::control::{Availability, ControlState, Selection, focus_stroke};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::fader::FaderAxis;
use crate::widgets::level_meter::{MeterAxis, MeterReading, follow_level, paint_beside_fader};
use crate::widgets::number_field::{NumberEdit, NumberField, NumberSpec, NumberValue};
use egui::{
    Align2, FontId, Id, Pos2, Rangef, Rect, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2,
    WidgetInfo, WidgetType,
};

const STRIP_WIDTH: f32 = 74.0;
const MASTER_WIDTH: f32 = 82.0;
/// Микшер не забирает у дорожек больше этой доли панели.
const LARGEST_SHARE: f32 = 0.45;
const PADDING: f32 = 6.0;
const NAME_HEIGHT: f32 = 16.0;
const ROLE_SIZE: f32 = TOOL_ICON;
const BALANCE_HEIGHT: f32 = 16.0;
const VALUE_HEIGHT: f32 = 22.0;
const BUTTONS_HEIGHT: f32 = 20.0;
const GAP: f32 = 4.0;
/// Ниже этого ползунок не слушается руки: ради него убирается остальное.
const LEAST_FADER: f32 = 64.0;
const FADER_WIDTH: f32 = 24.0;
const METER_WIDTH: f32 = 11.0;
const MARK_SIZE: f32 = 8.0;
const LOUDNESS_SIZE: f32 = 9.5;
/// Подписи шкалы ближе этого слипаются.
const LEAST_MARK_GAP: f32 = 10.0;
const MARKS_DB: [f64; 7] = [0.0, 12.0, -12.0, -24.0, 6.0, -6.0, -40.0];
const VALUE_STEP: f64 = 0.1;

/// Что стоит в полосе сверху вниз.
#[derive(Debug, Clone, Copy, PartialEq)]
struct StripParts {
    name: Rect,
    balance: Option<Rect>,
    fader: Rect,
    value: Option<Rect>,
    buttons: Option<Rect>,
}

impl StripParts {
    /// В низкой панели остаётся главное: ползунок и имя. Остальное возвращается с высотой,
    /// начиная с кнопок и числа.
    fn split(strip: Rect) -> Self {
        let mut rest = strip.shrink(PADDING);
        let mut spare = rest.height() - NAME_HEIGHT - GAP - LEAST_FADER;
        let mut fits = |height: f32| {
            let fits = spare >= height + GAP;
            if fits {
                spare -= height + GAP;
            }
            fits
        };
        let buttons = fits(BUTTONS_HEIGHT);
        let value = fits(VALUE_HEIGHT);
        let balance = fits(BALANCE_HEIGHT);
        let mut from_top = |height: f32| {
            let part = Rect::from_min_size(rest.min, Vec2::new(rest.width(), height));
            rest.min.y += height + GAP;
            part
        };
        let name = from_top(NAME_HEIGHT);
        let balance = balance.then(|| from_top(BALANCE_HEIGHT));
        let mut from_bottom = |height: f32| {
            let bottom = rest.left_bottom();
            let part =
                Rect::from_min_max(Pos2::new(bottom.x, bottom.y - height), rest.right_bottom());
            rest.max.y -= height + GAP;
            part
        };
        let buttons = buttons.then(|| from_bottom(BUTTONS_HEIGHT));
        let value = value.then(|| from_bottom(VALUE_HEIGHT));
        Self {
            name,
            balance,
            fader: rest,
            value,
            buttons,
        }
    }
}

/// Дорожки, у которых есть что сводить. Дорожка слоёв эффектов сама не звучит.
fn mixed_tracks(document: &Project) -> impl Iterator<Item = &Track> {
    document
        .tracks()
        .iter()
        .filter(|track| track.kind() == TrackKind::Audio && !track.is_narrow())
}

/// Сколько места справа забирает микшер в панели шириной `panel`.
pub(super) fn width(document: &Project, panel: f32) -> f32 {
    let wanted = mixed_tracks(document).count() as f32 * STRIP_WIDTH + MASTER_WIDTH;
    let least = MASTER_WIDTH + STRIP_WIDTH;
    wanted.min(panel * LARGEST_SHARE).max(least)
}

pub(super) fn show(
    ui: &mut Ui,
    area: Rect,
    state: &mut UiState,
    config: &AppConfig,
    documents: SoundDocuments<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let theme = &config.theme;
    if !area.is_positive() {
        return;
    }
    // Щелчок мимо ползунка остаётся в микшере и не достаётся тому, что под ним.
    ui.interact(area, Id::new("mixer_background"), Sense::click_and_drag());
    let border = Stroke::new(1.0, theme.border_control);
    ui.painter().vline(area.left(), area.y_range(), border);
    let master = Rect::from_min_max(Pos2::new(area.right() - MASTER_WIDTH, area.top()), area.max);
    let strips = Rect::from_min_max(area.min, Pos2::new(master.left(), area.bottom()));
    ui.painter().vline(master.left(), master.y_range(), border);
    let mut lane = ui.new_child(UiBuilder::new().max_rect(strips).id_salt("mixer_strips"));
    lane.set_clip_rect(strips.intersect(ui.clip_rect()));
    ScrollArea::horizontal()
        .id_salt("mixer_scroll")
        .auto_shrink([false, false])
        .show(&mut lane, |row| {
            let count = mixed_tracks(documents.shown).count();
            let size = Vec2::new(count as f32 * STRIP_WIDTH, strips.height());
            let (place, _) = row.allocate_exact_size(size, Sense::hover());
            for (index, track) in mixed_tracks(documents.shown).enumerate() {
                let left = place.left() + index as f32 * STRIP_WIDTH;
                let strip = Rect::from_min_size(
                    Pos2::new(left, place.top()),
                    Vec2::new(STRIP_WIDTH, strips.height()),
                );
                if strip.intersects(row.clip_rect()) {
                    let whom = [protocol::ObjectId::Track(track.id().value())];
                    deed::about(row, whom, |row| {
                        show_track(row, strip, state, config, documents, track, actions);
                    });
                }
            }
        });
    show_master(ui, master, state, config, documents, actions);
}

fn show_track(
    ui: &mut Ui,
    strip: Rect,
    state: &mut UiState,
    config: &AppConfig,
    documents: SoundDocuments<'_>,
    track: &Track,
    actions: &mut Vec<TimelineAction>,
) {
    let parts = StripParts::split(strip);
    let silenced = documents.shown.is_silenced(track, documents.shown.tracks());
    let ink = if silenced {
        config.theme.text_disabled
    } else {
        config.theme.text_primary
    };
    let name = sound_name(documents.shown, track);
    let mut rest = parts.name;
    let mark = Rect::from_center_size(
        Pos2::new(rest.left() + ROLE_SIZE / 2.0, rest.center().y),
        Vec2::splat(ROLE_SIZE),
    );
    rest.min.x = mark.right() + GAP;
    let quiet = if silenced {
        ink
    } else {
        config.theme.text_secondary
    };
    let place = (mark, "mixer_role");
    track_role::show(ui, place, documents, (track, quiet), config, actions);
    show_name(ui, rest, &name, ink);
    let hand = &mut state.timeline.sound_hand;
    if let Some(rect) = parts.balance {
        let place = FaderPlace {
            rect,
            axis: FaderAxis::Horizontal,
            salt: "mixer_balance",
            label: &format!("{name} balance"),
            level: None,
        };
        show_balance(ui, hand, documents, track, &place, config, actions);
    }
    let peaks = state.player.levels().track(track.id());
    let meter = Id::new(("mixer_level", track.id()));
    let reading = follow_level(ui.ctx(), meter, peaks);
    let target = FaderTarget::Volume(track.id());
    let label = format!("{name} mixer volume");
    let label = label.as_str();
    let hand = &mut state.timeline.sound_hand;
    show_fader(
        ui,
        parts.fader,
        hand,
        (documents, target, label),
        &reading,
        config,
        actions,
    );
    if let Some(rect) = parts.value {
        let volume = track.mix().volume;
        show_value(ui, rect, (target, volume), config, actions);
    }
    if let Some(rect) = parts.buttons {
        show_buttons(ui, rect, config, (track, &name), actions);
    }
}

fn show_master(
    ui: &mut Ui,
    strip: Rect,
    state: &mut UiState,
    config: &AppConfig,
    documents: SoundDocuments<'_>,
    actions: &mut Vec<TimelineAction>,
) {
    let parts = StripParts::split(strip);
    show_name(ui, parts.name, "Master", config.theme.text_primary);
    let levels = state.player.levels();
    let reading = follow_level(ui.ctx(), Id::new("mixer_master_level"), levels.output);
    let reduction = levels.reduction_db;
    let loudness = (levels.integrated, levels.short_term);
    let target = FaderTarget::Master;
    let label = "Master volume";
    let hand = &mut state.timeline.sound_hand;
    // У общего выхода нет баланса: на его месте громкость на слух.
    if let Some(rect) = parts.balance {
        show_loudness(ui, rect, loudness, config);
    }
    show_fader(
        ui,
        parts.fader,
        hand,
        (documents, target, label),
        &reading,
        config,
        actions,
    );
    if let Some(rect) = parts.value {
        let volume = documents.shown.settings().audio().master();
        show_value(ui, rect, (target, volume), config, actions);
    }
    if let Some(rect) = parts.buttons {
        show_limiter(ui, rect, (documents.shown, reduction), config, actions);
    }
}

fn show_name(ui: &Ui, rect: Rect, name: &str, ink: egui::Color32) {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let text = painter.layout_no_wrap(name.to_owned(), FontId::proportional(11.0), ink);
    // Длинное имя начинается с начала, короткое стоит посередине.
    let left = (rect.center().x - text.size().x / 2.0).max(rect.left());
    let top = rect.center().y - text.size().y / 2.0;
    painter.galley(Pos2::new(left, top), text, ink);
    ui.interact(rect, ui.id().with(("mixer_name", name)), Sense::hover())
        .on_hover_text(name);
}

/// Ползунок, шкала между ним и индикатором и сам индикатор.
fn show_fader(
    ui: &Ui,
    area: Rect,
    hand: &mut crate::state::sound_drag::SoundHand,
    (documents, target, label): (SoundDocuments<'_>, FaderTarget, &str),
    reading: &MeterReading,
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let left = Rect::from_min_size(area.min, Vec2::new(FADER_WIDTH, area.height()));
    let place = FaderPlace {
        rect: left,
        axis: FaderAxis::Vertical,
        salt: "mixer_volume",
        label,
        level: None,
    };
    show_volume(ui, hand, documents, target, &place, config, actions);
    // Индикатор той же высоты, что ход бегунка: ноль децибел у них на одной линии.
    let path = FaderAxis::Vertical.path(left);
    let bars = Rect::from_x_y_ranges(area.right() - METER_WIDTH..=area.right(), path.y_range());
    paint_beside_fader(ui.painter(), bars, MeterAxis::Upward, reading, config);
    paint_marks(ui, Rangef::new(left.right(), bars.left()), path, config);
}

/// Подписи шкалы. Важные идут первыми: в низкой полосе останутся они.
fn paint_marks(ui: &Ui, across: Rangef, path: Rect, config: &AppConfig) {
    let mut taken: Vec<f32> = Vec::new();
    for db in MARKS_DB {
        let y = path.bottom() - path.height() * share_of_db(db);
        if taken.iter().any(|other| (other - y).abs() < LEAST_MARK_GAP) {
            continue;
        }
        taken.push(y);
        ui.painter().text(
            Pos2::new(across.center(), y),
            Align2::CENTER_CENTER,
            format!("{:.0}", db.abs()),
            fonts::digits(MARK_SIZE),
            config.theme.text_disabled,
        );
    }
}

/// Громкость числом: её можно набрать.
fn show_value(
    ui: &mut Ui,
    rect: Rect,
    (target, volume): (FaderTarget, Volume),
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let mut cell = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .id(Id::new(("mixer_value", target))),
    );
    let spec = NumberSpec::new("volume", "Volume in dB")
        .range(Volume::SILENT.db()..=Volume::LOUDEST.db())
        .step(VALUE_STEP)
        .decimals(1)
        .width(rect.width());
    let value = NumberValue::Single(volume.db());
    let field = deed::leading(&mut cell, target.leads_to(), |cell| {
        NumberField::new(spec, value, config).show(cell, Availability::enabled())
    });
    if field.response.drag_started() {
        actions.push(EditorAction::BeginGesture.into());
    }
    if let NumberEdit::Changed(db) = field.edit {
        let command = volume_command(target, Volume::from_db(db));
        // Вне протяжки показанное сразу становится обычной правкой.
        actions.extend(command.map(|command| EditorAction::Preview(command).into()));
    }
    if field.response.drag_stopped() {
        actions.push(EditorAction::CommitGesture.into());
    }
}

fn show_buttons(
    ui: &Ui,
    rect: Rect,
    config: &AppConfig,
    (track, name): (&Track, &str),
    actions: &mut Vec<TimelineAction>,
) {
    let half = Vec2::new((rect.width() - GAP) / 2.0, rect.height());
    let solo = Rect::from_min_size(rect.min, half);
    let mute = solo.translate(Vec2::new(half.x + GAP, 0.0));
    let (is_solo, is_muted) = (track.mix().solo, track.muted());
    let solo_state = TrackState::Solo(!is_solo);
    let mute_state = TrackState::Muted(!is_muted);
    for (place, letter, verb, on, state, name_of_deed) in [
        (solo, "S", "Solo", is_solo, solo_state, "track.set_solo"),
        (mute, "M", "Mute", is_muted, mute_state, "track.set_muted"),
    ] {
        let id = Id::new(("mixer_button", track.id(), letter));
        let tooltip = format!("{verb} {name} in mixer");
        let button = letter_button(ui, (place, id), letter, Selection::of(on), &tooltip, config);
        if button.leads_to(&[name_of_deed]).clicked() {
            request(track.id(), state, actions);
        }
    }
}

fn request(track: TrackId, state: TrackState, actions: &mut Vec<TimelineAction>) {
    let command = EditorCommand::SetTrackState { track, state };
    actions.push(EditorAction::Command(command).into());
}

/// Громкость на слух: одно число с начала игры, подробности — в подсказке.
fn show_loudness(
    ui: &Ui,
    rect: Rect,
    (integrated, short_term): (Option<f64>, Option<f64>),
    config: &AppConfig,
) {
    let number = |value: Option<f64>| {
        value.map_or("–".to_owned(), |value| {
            format!("{value:.1}").replace('-', "−")
        })
    };
    let theme = &config.theme;
    let ink = if integrated.is_some() {
        theme.text_primary
    } else {
        theme.text_disabled
    };
    let text = format!("{} LUFS", number(integrated));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        &text,
        fonts::digits(LOUDNESS_SIZE),
        ink,
    );
    let response = ui.interact(rect, Id::new("mixer_loudness"), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
    response.on_hover_text(format!(
        "How loud it sounds since you pressed play.\nLast 3 seconds: {} LUFS",
        number(short_term)
    ));
}

/// Запас под пределом, который ставит нажатие: столько просят площадки для показа.
const SAFE_CEILING_DB: f64 = -1.0;

/// Ограничитель: выше какого уровня звук не выпускают и убавляет ли он прямо сейчас.
/// Нажатие оставляет под пределом запас или убирает его.
fn show_limiter(
    ui: &Ui,
    rect: Rect,
    (document, reduction_db): (&Project, f32),
    config: &AppConfig,
    actions: &mut Vec<TimelineAction>,
) {
    let theme = &config.theme;
    let settings = document.project_settings();
    let ceiling = settings.audio().ceiling();
    let response = ui.interact(rect, Id::new("mixer_limiter"), Sense::click());
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    if state.is_engaged() {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    ui.painter().rect_stroke(
        rect,
        SMALL_RADIUS,
        focus_stroke(theme, state, 1.5),
        egui::StrokeKind::Inside,
    );
    let reduced = Volume::from_db(-f64::from(reduction_db));
    let working = reduction_db >= 0.1;
    let ink = if working {
        theme.level_loud
    } else {
        theme.text_secondary
    };
    let text = if working {
        format!("Limit {}", volume_text(reduced))
    } else {
        format!("Max {:.0} dB", ceiling.db())
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        &text,
        FontId::proportional(10.5),
        ink,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Peak limit"));
    let response = response.leads_to(&["project.set"]);
    let hint = "Turns down the loudest moments so the sound never crackles.\n\
        Click to switch between 0 dB and -1 dB: the margin helps after upload.";
    if response.on_hover_text(hint).clicked() {
        let next = if ceiling == Volume::UNITY {
            Volume::from_db(SAFE_CEILING_DB)
        } else {
            Volume::UNITY
        };
        let edits = vec![SettingsEdit::Ceiling(next)];
        actions.push(EditorAction::Command(EditorCommand::EditProjectSettings { edits }).into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(height: f32) -> StripParts {
        let size = Vec2::new(STRIP_WIDTH, height);
        StripParts::split(Rect::from_min_size(Pos2::ZERO, size))
    }

    #[test]
    fn a_low_panel_keeps_the_fader_usable() {
        let tall = strip(240.0);
        assert!(tall.balance.is_some() && tall.value.is_some() && tall.buttons.is_some());
        let mut before = 0;
        for height in 60..300 {
            let parts = strip(height as f32);
            let shown = [parts.balance, parts.value, parts.buttons];
            let count = shown.iter().flatten().count();
            assert!(count >= before, "с высотой части только возвращаются");
            before = count;
            if height > 100 {
                assert!(
                    parts.fader.height() >= LEAST_FADER - 1.0,
                    "{height}: {parts:?}"
                );
            }
            let below = [Some(parts.fader), parts.value, parts.buttons];
            let below: Vec<Rect> = below.into_iter().flatten().collect();
            assert!(
                below
                    .windows(2)
                    .all(|pair| pair[0].bottom() <= pair[1].top())
            );
        }
    }
}
