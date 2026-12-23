//! Время клипа в инспекторе: плавное появление, скорость и направление.

use super::rows::{
    Edits, Home, NumberEditor, NumberRowSpec, TypedRange, label_column, number_row, section_header,
};
use super::selection_view::{InspectorSelection, PropertyValue};
use super::speed_presets;
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::media::MediaKind;
use crate::model::project::{Clip, ClipFades, ClipMotion, Speed};
use crate::model::speed_curve::{FrameFill, SPEED_RANGE, SoundPitch, SpeedRendering};
use crate::model::time::Time;
use crate::widgets::chrome::SliderScale;
use crate::widgets::chrome::toggle_switch_with;
use crate::widgets::control::{Availability, Selection};
use egui::Ui;

/// Скорость отображается и редактируется с точностью до сотых, поэтому `0.5x` не теряется.
const SPEED_STEP: f64 = 0.01;
const SPEED_DECIMALS: u8 = 2;
const FADE_STEP: f64 = 0.05;
const FADE_DECIMALS: u8 = 2;

/// Нарастание и затухание: у картинки это прозрачность, у звука — громкость.
pub(super) fn show_fades(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if section_header(ui, config, "Fades", Some("Reset fades"), availability) {
        edits
            .commands
            .extend(selection.change_fades(|_| ClipFades::default()));
    }
    let longest = selection.shortest_duration().as_secs_f64() as f32;
    let mut row = |label, id_salt, read: fn(ClipFades) -> Time| {
        let spec = NumberRowSpec {
            label,
            id_salt,
            range: 0.0..=longest,
            typed: TypedRange::AsSlider,
            suffix: "s",
            decimals: FADE_DECIMALS,
            step: FADE_STEP,
            scale: SliderScale::Linear,
            home: Home::At(0.0),
        };
        let value = selection.clip_value(|clip| read(clip.fades()).as_secs_f64() as f32);
        let entered = number_row(ui, config, spec, value, availability, &mut edits.drag).value?;
        // Границы строки не пропускают ни отрицательных, ни бесконечных чисел.
        Time::try_from_secs_f64(f64::from(entered)).ok()
    };
    if let Some(length) = row("Fade in", "fade-in", ClipFades::fade_in) {
        let change = |fades: ClipFades| ClipFades::new(length, fades.fade_out());
        edits.commands.extend(selection.change_fades(change));
    }
    if let Some(length) = row("Fade out", "fade-out", ClipFades::fade_out) {
        let change = |fades: ClipFades| ClipFades::new(fades.fade_in(), length);
        edits.commands.extend(selection.change_fades(change));
    }
}

fn show_direction(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    const LABEL: &str = "Play backward";
    let reversed = selection.clip_value(|clip| clip.motion() == ClipMotion::Reverse);
    ui.horizontal(|row| {
        label_column(row, LABEL, config);
        let on = reversed == PropertyValue::Single(true);
        if toggle_switch_with(row, Selection::of(on), LABEL, availability, config).clicked() {
            edits.commands.extend(selection.set_reversed(!on));
        }
    });
}

/// Скорость хранится точно в `Speed`, UI преобразует только явно подтверждённый множитель.
///
/// Отдаёт правку ползунка отдельно: её считают от клипа, каким он был в начале протяжки.
pub(super) fn show_speed(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) -> Option<EditorCommand> {
    if section_header(ui, config, "Speed", Some("Reset speed"), availability) {
        edits.commands.extend(selection.set_reversed(false));
        edits.commands.extend(selection.set_speed(Speed::NORMAL));
    }
    // Стоп-кадр длится сколько угодно: ни скорости, ни направления у него нет.
    if selection.clip_value(Clip::motion).single() == Some(&ClipMotion::Hold) {
        ui.colored_label(
            config.theme.text_secondary,
            "Still frame: trim the clip to change its length.",
        );
        return None;
    }
    show_direction(ui, config, selection, availability, edits);
    let row = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip speed",
            id_salt: "speed",
            range: SPEED_RANGE,
            typed: TypedRange::AsSlider,
            suffix: "x",
            decimals: SPEED_DECIMALS,
            step: SPEED_STEP,
            scale: SliderScale::Logarithmic,
            home: Home::At(1.0),
        },
        selection.speed_multiplier(),
        availability,
        &mut edits.drag,
    );
    if let Some(preset) = speed_presets::show(ui, config, availability) {
        edits.commands.extend(selection.apply_speed_preset(preset));
    }
    show_rendering(ui, config, selection, availability, edits);
    let multiplier = row.value?;
    selection.set_overall_speed(match row.edited_with {
        NumberEditor::Slider => near_normal(multiplier),
        NumberEditor::Field => multiplier,
    })
}

/// Рядом с обычной скоростью ползунок к ней прилипает: иначе попасть в неё трудно. Число,
/// набранное руками, остаётся каким набрали.
fn near_normal(multiplier: f32) -> f32 {
    const PULL: f32 = 0.03;
    if (multiplier - 1.0).abs() < PULL {
        1.0
    } else {
        multiplier
    }
}

/// Что делать со звуком и кадрами. У обычной скорости выбирать нечего.
fn show_rendering(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    edits: &mut Edits,
) {
    if selection
        .clip_value(|clip| clip.speed().is_normal())
        .single()
        == Some(&true)
    {
        return;
    }
    let rendering = selection.clip_value(Clip::speed_rendering);
    let mut switch = |label: &str, hint: &str, on: bool| {
        ui.horizontal(|row| {
            label_column(row, label, config);
            let switch = toggle_switch_with(row, Selection::of(on), label, availability, config);
            switch.on_hover_text(hint).clicked()
        })
        .inner
    };
    let all = |read: fn(&SpeedRendering) -> bool| rendering.single().is_some_and(read);
    if selection
        .clips()
        .any(|clip| clip.stream() == MediaKind::Audio)
    {
        let keeps = all(|rendering| rendering.pitch == SoundPitch::Keep);
        let hint = "On: voices sound natural. Off: pitch follows speed, like a record player.";
        if switch("Keep pitch", hint, keeps) {
            let pitch = if keeps {
                SoundPitch::FollowSpeed
            } else {
                SoundPitch::Keep
            };
            let change = |rendering: &mut SpeedRendering| rendering.pitch = pitch;
            edits
                .commands
                .extend(selection.change_speed_rendering(change));
        }
    }
    // Составной клип рисуется заново на каждый кадр: повторять и смешивать в нём нечего.
    if selection
        .clips()
        .any(|clip| clip.stream() == MediaKind::Video && clip.compound().is_none())
    {
        let blends = all(|rendering| rendering.frames == FrameFill::Blend);
        let hint = "Mixes neighbouring frames: softer slow motion, motion blur on fast parts.";
        if switch("Blend frames", hint, blends) {
            let frames = if blends {
                FrameFill::Repeat
            } else {
                FrameFill::Blend
            };
            let change = |rendering: &mut SpeedRendering| rendering.frames = frames;
            edits
                .commands
                .extend(selection.change_speed_rendering(change));
        }
    }
}
