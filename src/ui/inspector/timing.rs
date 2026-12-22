//! Время клипа в инспекторе: плавное появление, скорость и направление.

use super::rows::{DragLifecycle, NumberRowSpec, label_column, number_row, section_header};
use super::selection_view::{InspectorSelection, PropertyValue};
use crate::config::AppConfig;
use crate::editor::EditorCommand;
use crate::model::project::{Clip, ClipFades, ClipMotion, Speed};
use crate::model::time::Time;
use crate::widgets::chrome::toggle_switch_with;
use crate::widgets::control::{Availability, Selection};
use egui::Ui;

/// Границы постоянной скорости: вне них монтажная модель не принимает значение.
const SPEED_MIN: f32 = 0.1;
const SPEED_MAX: f32 = 4.0;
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
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) {
    if section_header(ui, config, "Fades", Some("Reset fades"), availability) {
        commands.extend(selection.change_fades(|_| ClipFades::default()));
    }
    let longest = selection.shortest_duration().as_secs_f64() as f32;
    let mut row = |label, id_salt, read: fn(ClipFades) -> Time| {
        let spec = NumberRowSpec {
            label,
            id_salt,
            range: 0.0..=longest,
            suffix: "s",
            decimals: FADE_DECIMALS,
            step: FADE_STEP,
        };
        let value = selection.clip_value(|clip| read(clip.fades()).as_secs_f64() as f32);
        let entered = number_row(ui, config, spec, value, availability, drag).value?;
        // Границы строки не пропускают ни отрицательных, ни бесконечных чисел.
        Time::try_from_secs_f64(f64::from(entered)).ok()
    };
    if let Some(length) = row("Fade in", "fade-in", ClipFades::fade_in) {
        let change = |fades: ClipFades| ClipFades::new(length, fades.fade_out());
        commands.extend(selection.change_fades(change));
    }
    if let Some(length) = row("Fade out", "fade-out", ClipFades::fade_out) {
        let change = |fades: ClipFades| ClipFades::new(fades.fade_in(), length);
        commands.extend(selection.change_fades(change));
    }
}

fn show_direction(
    ui: &mut Ui,
    config: &AppConfig,
    selection: &InspectorSelection<'_>,
    availability: Availability,
    commands: &mut Vec<EditorCommand>,
) {
    const LABEL: &str = "Play backward";
    let reversed = selection.clip_value(|clip| clip.motion() == ClipMotion::Reverse);
    ui.horizontal(|row| {
        label_column(row, LABEL, config);
        let on = reversed == PropertyValue::Single(true);
        if toggle_switch_with(row, Selection::of(on), LABEL, availability, config).clicked() {
            commands.extend(selection.set_reversed(!on));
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
    drag: &mut DragLifecycle,
    commands: &mut Vec<EditorCommand>,
) -> Option<EditorCommand> {
    if section_header(ui, config, "Speed", Some("Reset speed"), availability) {
        commands.extend(selection.set_reversed(false));
        commands.extend(selection.set_speed(Speed::NORMAL));
    }
    // Стоп-кадр длится сколько угодно: ни скорости, ни направления у него нет.
    if selection.clip_value(Clip::motion).single() == Some(&ClipMotion::Hold) {
        ui.colored_label(
            config.theme.text_secondary,
            "Still frame: trim the clip to change its length.",
        );
        return None;
    }
    show_direction(ui, config, selection, availability, commands);
    let multiplier = number_row(
        ui,
        config,
        NumberRowSpec {
            label: "Clip speed",
            id_salt: "speed",
            range: SPEED_MIN..=SPEED_MAX,
            suffix: "x",
            decimals: SPEED_DECIMALS,
            step: SPEED_STEP,
        },
        selection.speed_multiplier(),
        availability,
        drag,
    )
    .value?;
    // NumberRow нормализует значение в документный диапазон 0.1..=4.0 до этой границы.
    let speed = Speed::from_multiplier(multiplier)
        .expect("speed NumberRow range must remain valid for the document model");
    selection.set_speed(speed)
}
