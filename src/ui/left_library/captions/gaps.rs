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
        control::{Availability, Selection},
        number_field::{FIELD_HEIGHT, NumberEdit, NumberField, NumberSpec, NumberValue},
    },
    workspace::settings::GapSettings,
};
use egui::{Align, FontId, Label, Layout, RichText, Ui, Vec2};
use std::ops::RangeInclusive;

const ROW_GAP: f32 = 6.0;
const BUTTON_GAP: f32 = 8.0;
const BOTTOM_GAP: f32 = 8.0;
const FIELD_WIDTH: f32 = 52.0;
/// Кегль слов рядом с числами: такой же, как у обычной подписи.
const WORD_SIZE: f32 = 13.0;
/// Перетаскивание меняет паузу на столько секунд за шаг.
const STEP: f64 = 0.05;

/// Сколько места снизу занимает полоса, пока её строки не переносятся.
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
        let whom = [
            "gaps.shorten_pauses",
            "gaps.longer_than_ms",
            "gaps.leave_ms",
        ];
        deed::about(ui, whom, |ui| pause_row(ui, &mut rules, config));
        let music = state.transcript.music;
        music::line_with_keep(ui, FIELD_HEIGHT, music, config, actions, |row| {
            row.spacing_mut().item_spacing.x = BUTTON_GAP;
            let hint = "Finds a voice without words: uh, um. \
                    It misses some and is sometimes wrong, so listen before you shorten.";
            let label = "Hesitations (experimental)";
            let position = Selection::of(rules.cuts_hums);
            let pressed = deed::about(row, ["gaps.cut_hesitations"], |row| {
                music::labelled_switch(row, position, label, hint, config)
            });
            if pressed {
                rules.cuts_hums = !rules.cuts_hums;
            }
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
    // В узкой панели кнопки и итог переходят на новую строку.
    ui.horizontal_wrapped(|row| {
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
        let text = RichText::new(text).color(config.theme.text_secondary);
        // Итог переносится целиком, а не по словам.
        row.add(Label::new(text).extend());
    });
    let asked = asked.into_iter().map(TranscriptAction::Gaps);
    actions.extend(asked.map(LibraryAction::Transcript));
}

/// Какие паузы считать длинными и сколько от них оставить. Строка читается фразой:
/// «паузы дольше 0,7 с до 0,3 с».
fn pause_row(ui: &mut Ui, rules: &mut GapRules, config: &AppConfig) {
    let hint = "Shortens every silence between words that is too long.";
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing.x = BUTTON_GAP;
        row.set_row_height(FIELD_HEIGHT);
        let position = Selection::of(rules.shortens_pauses);
        if music::labelled_switch(row, position, "Pauses", hint, config) {
            rules.shortens_pauses = !rules.shortens_pauses;
        }
        let availability = if rules.shortens_pauses {
            Availability::enabled()
        } else {
            Availability::disabled("Turn on Pauses first.")
        };
        let spec = NumberSpec::new("pause-longer-than", "Shorten pauses longer than");
        let limits = GapSettings::LONGER_THAN_MS;
        worded_field(row, "over", config, |unit| {
            let time = &mut rules.longer_than;
            seconds_field(unit, spec, limits, time, availability, config);
        });
        let spec = NumberSpec::new("pause-leave", "Leave of each pause");
        let limits = GapSettings::LEAVE_MS;
        worded_field(row, "to", config, |unit| {
            let time = &mut rules.leave;
            seconds_field(unit, spec, limits, time, availability, config);
        });
    });
}

/// Слово фразы и число после него одним куском: в узкой панели они переносятся вместе.
fn worded_field(row: &mut Ui, word: &str, config: &AppConfig, field: impl FnOnce(&mut Ui)) {
    let color = config.theme.text_secondary;
    let font = FontId::proportional(WORD_SIZE);
    let written = row.painter().layout_no_wrap(word.to_owned(), font, color);
    let width = written.size().x.ceil() + BUTTON_GAP + FIELD_WIDTH;
    let size = Vec2::new(width, FIELD_HEIGHT);
    row.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |unit| {
        unit.spacing_mut().item_spacing.x = BUTTON_GAP;
        unit.colored_label(color, word);
        field(unit);
    });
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
