//! Кнопка записи в заголовке раздела и то, что под ней: что делать дальше и как снимать.
use super::rows::{
    Edits, HeaderButton, Home, NumberRowSpec, TypedRange, details_open, header, label_column,
    number_row,
};
use super::selection_view::{InspectorSelection, PropertyValue};
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    state::recording::RecordRequest,
    widgets::{
        chrome::{
            IconButtonSpec, SliderScale, icon_button_with, report_button_accessibility,
            toggle_switch_with,
        },
        control::{Availability, ControlState, ControlStyle, Selection, allocate_control},
    },
    workspace::RecordingSettings,
};
use egui::{Align2, FontId, RichText, Sense, Ui, Vec2};

const BUTTON: Vec2 = Vec2::new(68.0, 20.0);
const DOT: f32 = 3.5;
const OUTSIDE_CLIP_REASON: &str = "Move the playhead inside this clip to record a movement.";
const RESET_BUTTON: f32 = 20.0;

/// Заголовок раздела со сбросом и записью. `true` — нажали сброс.
pub(super) fn header_with_record(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    title: &str,
    reset: HeaderButton<'_>,
    availability: Availability,
    edits: &mut Edits,
) -> bool {
    let is_reset = header(ui, config, title, |end| {
        let spec = IconButtonSpec {
            size: RESET_BUTTON,
            kind: reset.icon,
            color: config.theme.text_secondary,
            selection: Selection::Normal,
            tooltip: reset.label,
        };
        let is_reset = icon_button_with(end, spec, availability, config).clicked();
        button(end, config, selection, availability, edits);
        is_reset
    });
    deed::leading(ui, &["settings.set"], |ui| {
        help(ui, config, selection, edits)
    });
    is_reset
}

fn button(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    // У нескольких клипов разные шкалы времени: вести их одной рукой нечего.
    let Some((clip, desk)) = selection.single_clip().zip(selection.recording()) else {
        return;
    };
    let is_armed = desk.armed() == Some(clip.id());
    // Под курсором другого клипа вести нечего: показ не дал бы увидеть, что записано.
    let availability = if is_armed || clip.timeline().contains(selection.playhead()) {
        availability
    } else {
        Availability::disabled(OUTSIDE_CLIP_REASON)
    };
    let response = allocate_control(ui, BUTTON, Sense::click(), availability);
    let state = ControlState::of(&response, Selection::of(is_armed), availability);
    let style = ControlStyle::ghost(&config.theme);
    let painter = ui.painter();
    let place = response.rect;
    painter.rect_filled(place, place.height() / 2.0, style.fill(state));
    let color = if is_armed {
        config.theme.accent
    } else if state.is_engaged() {
        style.text(state)
    } else {
        config.theme.text_secondary
    };
    let dot = place.left_center() + Vec2::new(11.0, 0.0);
    painter.circle_filled(dot, DOT, color);
    let label = desk.take().filter(|_| is_armed).map_or_else(
        || "Record".to_owned(),
        |take| format!("{:.1} s", take.length.as_secs_f64()),
    );
    let text = dot + Vec2::new(8.0, 0.0);
    painter.text(
        text,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5),
        color,
    );
    let hint = if is_armed {
        "Stop waiting for a movement to record"
    } else {
        "Record a movement by hand"
    };
    report_button_accessibility(&response, availability, hint);
    let response = response.leads_to(&["knob.record"]);
    let about = "Playback starts when you drag the clip or a slider, and your movement becomes a few keyframes";
    let told = availability
        .reason()
        .map_or_else(|| format!("{hint}\n{about}"), str::to_owned);
    if response.on_hover_text(told).clicked() {
        edits.recording = Some(if is_armed {
            RecordRequest::Disarm
        } else {
            RecordRequest::Arm(clip.id())
        });
    }
}

/// Пока запись взведена, под заголовком сказано, что делать, и лежат её настройки.
fn help(ui: &mut Ui, config: &AppConfig, selection: &InspectorSelection<'_>, edits: &mut Edits) {
    let Some((clip, desk)) = selection.single_clip().zip(selection.recording()) else {
        return;
    };
    if desk.armed() != Some(clip.id()) {
        return;
    }
    // Обе подсказки в одну строку: с началом дубля ползунок не должен уехать из-под мыши.
    let text = if desk.take().is_some() {
        "Recording. Let go to finish"
    } else {
        "Drag the clip or any slider to start"
    };
    ui.label(
        RichText::new(text)
            .size(11.5)
            .color(config.theme.text_secondary),
    );
    if !details_open(ui, "record", config) {
        return;
    }
    let mut settings = desk.settings;
    let usual = RecordingSettings::default();
    let limits = RecordingSettings::LIMITS;
    let number = |ui: &mut Ui, label, id_salt, suffix, most: f32, value: f32, home: f32| {
        let spec = NumberRowSpec {
            label,
            id_salt,
            range: 0.0..=most,
            typed: TypedRange::AsSlider,
            suffix,
            decimals: 2,
            step: 0.01,
            scale: SliderScale::Linear,
            home: Home::At(home),
        };
        let shown = PropertyValue::Single(value);
        // Настройка — не правка монтажа: своего жеста и записи в истории у неё нет.
        let mut drag = super::rows::DragLifecycle::default();
        let row = number_row(ui, config, spec, shown, Availability::enabled(), &mut drag);
        row.value.unwrap_or(value)
    };
    settings.smoothing_seconds = number(
        ui,
        "Smooth",
        "record-smooth",
        " s",
        limits.smoothing_seconds,
        settings.smoothing_seconds,
        usual.smoothing_seconds,
    );
    settings.looseness_percent = number(
        ui,
        "Fewer keys",
        "record-loose",
        "%",
        limits.looseness_percent,
        settings.looseness_percent,
        usual.looseness_percent,
    );
    for (label, is_on) in [
        ("Stay ready", &mut settings.stays_armed),
        ("Back to start", &mut settings.returns_to_start),
    ] {
        ui.horizontal(|row| {
            label_column(row, label, config);
            let state = Selection::of(*is_on);
            let enabled = Availability::enabled();
            if toggle_switch_with(row, state, label, enabled, config).clicked() {
                *is_on = !*is_on;
            }
        });
    }
    if let Some(touched) = Touched::between(desk.settings, settings) {
        edits.recording = Some(RecordRequest::Settings(touched));
    }
}
