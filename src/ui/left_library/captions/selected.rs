//! Полоса под текстом: что сделать с выделенными словами.
use super::{correcting, music};
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    state::{UiState, speech_selection::SelectedWords},
    theme::shape::BUTTON_HEIGHT,
    ui::{
        left_library::{LibraryAction, TranscriptAction},
        notices,
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::SWITCH_SIZE,
        control::Availability,
    },
};
use egui::Ui;

const ROW_GAP: f32 = 6.0;
const BUTTON_GAP: f32 = 8.0;
const BOTTOM_GAP: f32 = 8.0;

/// Сколько места снизу занимает полоса, пока её строки не переносятся.
pub(super) const HEIGHT: f32 = BUTTON_HEIGHT + SWITCH_SIZE.y + ROW_GAP * 3.0 + BOTTOM_GAP;

pub(super) fn show(
    ui: &mut Ui,
    words: &SelectedWords<'_>,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    ui.add_space(ROW_GAP);
    let music = state.transcript.music;
    music::line_with_keep(ui, SWITCH_SIZE.y, music, config, actions, |row| {
        let count = words.iter().count();
        let text = notices::selected_words(count, words.length());
        row.colored_label(config.theme.text_secondary, text);
    });
    let mut ask = |action| actions.push(LibraryAction::Transcript(action));
    // В узкой панели кнопки переходят на новую строку.
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing.x = BUTTON_GAP;
        let mut button = |label, look, hint, action: &TranscriptAction| {
            let availability = Availability::enabled();
            let button = labelled_button(row, None, label, look, availability, config);
            button
                .leads_to(action.leads_to())
                .on_hover_text(hint)
                .clicked()
        };
        if words.has_heard() {
            let hint = "Cuts these words out of the video (Delete)";
            let action = TranscriptAction::Cut;
            if button("Cut", ButtonLook::Contrast, hint, &action) {
                ask(action);
            }
        }
        if words.has_cut() {
            let hint = "Puts the crossed-out words back";
            let action = TranscriptAction::Restore;
            if button("Restore", ButtonLook::Raised, hint, &action) {
                ask(action);
            }
        }
        if words.correctable().is_some() {
            let hint = "Fixes the text, the video stays (double-click)";
            let action = TranscriptAction::Correct;
            if button("Correct", ButtonLook::Raised, hint, &action) {
                correcting::open(row.ctx());
                ask(action);
            }
        }
    });
}
