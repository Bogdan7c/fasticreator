//! Полоса под текстом: какие паузы и запинки укоротить.
use super::music;
use crate::preferences::touched::Touched;
use crate::widgets::deed::{self, LeadsTo as _};
use crate::{
    config::AppConfig,
    model::time::{TICKS_PER_SECOND, Time},
    spoken::gaps::GapRules,
    state::{
        UiState,
        transcript::{GapsView, TranscriptStage},
    },
    theme::shape::BUTTON_HEIGHT,
    ui::{
        left_library::{GapsAction, LibraryAction, TranscriptAction},
        notices,
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::toggle_switch_with,
        control::{Availability, Selection},
        number_field::{FIELD_HEIGHT, NumberEdit, NumberField, NumberSpec, NumberValue},
    },
    workspace::settings::GapSettings,
};
use egui::Ui;
use std::ops::RangeInclusive;

const ROW_GAP: f32 = 6.0;
const BUTTON_GAP: f32 = 8.0;
const BOTTOM_GAP: f32 = 8.0;
const FIELD_WIDTH: f32 = 52.0;
/// Перетаскивание меняет паузу на столько секунд за шаг.
const STEP: f64 = 0.05;

/// Сколько места снизу занимает полоса.
pub(super) const HEIGHT: f32 = FIELD_HEIGHT * 2.0 + BUTTON_HEIGHT + ROW_GAP * 4.0 + BOTTOM_GAP;

pub(super) fn show(
    ui: &mut Ui,
    gaps: &GapsView,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let mut rules = gaps.rules;
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    ui.add_space(ROW_GAP);
    deed::leading(ui, &["settings.set"], |ui| {
        pause_row(ui, &mut rules, config);
        line(ui, |row| {
            let hint = "Finds a voice without words: uh, um. \
                    It misses some and is sometimes wrong, so listen before you shorten.";
            let label = "Hesitations (experimental)";
            if switch(row, rules.cuts_hums, label, hint, config) {
                rules.cuts_hums = !rules.cuts_hums;
            }
            music::keep_switch(row, state.transcript.music, config, actions);
        });
    });
    let mut asked = Vec::new();
    let touched = Touched::between(gaps.rules, rules);
    asked.extend(touched.map(GapsAction::SetRules));
    let chosen = gaps.found.chosen(&gaps.skipped);
    let count = chosen.clone().count();
    let shorter = chosen.map(|gap| gap.cut.duration().ticks()).sum();
    let ready = if state.transcript.stage != TranscriptStage::Done {
        Availability::disabled("Transcribe all the speech first.")
    } else if !gaps.is_heard {
        Availability::disabled(notices::STILL_LISTENING)
    } else if count == 0 {
        Availability::disabled("Nothing to shorten with these settings.")
    } else {
        Availability::enabled()
    };
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = BUTTON_GAP;
        let mut button = |label, look, availability, hint, action: &GapsAction| {
            let button = labelled_button(row, None, label, look, availability, config);
            let button = button.leads_to(action.leads_to());
            button.on_hover_text(hint).clicked()
        };
        let hint = "Cuts all the marked places at once. One undo brings them back.";
        if button(
            "Shorten",
            ButtonLook::Contrast,
            ready,
            hint,
            &GapsAction::Shorten,
        ) {
            asked.push(GapsAction::Shorten);
        }
        if gaps.is_on_trial {
            let hint = "Back to the video as it is (Space)";
            if button(
                "Stop",
                ButtonLook::Raised,
                Availability::enabled(),
                hint,
                &GapsAction::StopListening,
            ) {
                asked.push(GapsAction::StopListening);
            }
        } else {
            let hint = "Plays the video as if it were already shortened. Nothing changes yet.";
            if button(
                "Listen",
                ButtonLook::Raised,
                ready,
                hint,
                &GapsAction::Listen,
            ) {
                asked.push(GapsAction::Listen);
            }
        }
        let hint = "Closes this tool. The settings stay.";
        if button(
            "Done",
            ButtonLook::Raised,
            Availability::enabled(),
            hint,
            &GapsAction::Close,
        ) {
            asked.push(GapsAction::Close);
        }
        let text = notices::gaps_found(count, Time::from_ticks(shorter));
        row.colored_label(config.theme.text_secondary, text);
    });
    let asked = asked.into_iter().map(TranscriptAction::Gaps);
    actions.extend(asked.map(LibraryAction::Transcript));
}

/// Какие паузы считать длинными и сколько от них оставить. Строка читается фразой:
/// «паузы дольше 0,7 с до 0,3 с».
fn pause_row(ui: &mut Ui, rules: &mut GapRules, config: &AppConfig) {
    let hint = "Shortens every silence between words that is too long.";
    line(ui, |row| {
        if switch(row, rules.shortens_pauses, "Pauses", hint, config) {
            rules.shortens_pauses = !rules.shortens_pauses;
        }
        let availability = if rules.shortens_pauses {
            Availability::enabled()
        } else {
            Availability::disabled("Turn on Pauses first.")
        };
        let secondary = config.theme.text_secondary;
        row.colored_label(secondary, "over");
        let spec = NumberSpec::new("pause-longer-than", "Shorten pauses longer than");
        let limits = GapSettings::LONGER_THAN_MS;
        seconds_field(
            row,
            spec,
            limits,
            &mut rules.longer_than,
            availability,
            config,
        );
        row.colored_label(secondary, "to");
        let spec = NumberSpec::new("pause-leave", "Leave of each pause");
        let limits = GapSettings::LEAVE_MS;
        seconds_field(row, spec, limits, &mut rules.leave, availability, config);
    });
}

/// Строка полосы: содержимое стоит по середине её высоты.
fn line(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|row| {
        row.set_min_height(FIELD_HEIGHT);
        row.spacing_mut().item_spacing.x = BUTTON_GAP;
        content(row);
    });
}

/// Отвечает, переключили ли.
fn switch(row: &mut Ui, is_on: bool, label: &str, hint: &str, config: &AppConfig) -> bool {
    let enabled = Availability::enabled();
    let switch = toggle_switch_with(row, Selection::of(is_on), label, enabled, config);
    music::switch_label(row, label, config).on_hover_text(hint);
    switch.on_hover_text(hint).clicked()
}

fn seconds_field(
    row: &mut Ui,
    spec: NumberSpec<'_>,
    limits: RangeInclusive<u32>,
    time: &mut Time,
    availability: Availability,
    config: &AppConfig,
) {
    let seconds = |milliseconds: u32| f64::from(milliseconds) / 1000.0;
    let spec = spec
        .range(seconds(*limits.start())..=seconds(*limits.end()))
        .step(STEP)
        .decimals(2)
        .suffix(" s")
        .width(FIELD_WIDTH);
    let value = NumberValue::Single(time.as_secs_f64());
    let field = NumberField::new(spec, value, config).show(row, availability);
    if let NumberEdit::Changed(seconds) = field.edit {
        *time = Time::from_ticks((seconds * TICKS_PER_SECOND as f64).round() as i64);
    }
}
