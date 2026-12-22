//! Полоса под текстом: что сделать с выделенными словами.
use crate::{
    config::AppConfig,
    state::{UiState, speech_selection::SelectedWords, transcript::MusicOnMontage},
    theme::shape::BUTTON_HEIGHT,
    ui::{
        left_library::{LibraryAction, TranscriptAction},
        notices,
    },
    widgets::{
        button::{ButtonLook, labelled_button},
        chrome::{SWITCH_SIZE, toggle_switch_with},
        control::{Availability, Selection},
    },
};
use egui::{Align, Layout, Ui};

const ROW_GAP: f32 = 6.0;
const BUTTON_GAP: f32 = 8.0;
const BOTTOM_GAP: f32 = 8.0;
const LABEL_SIZE: f32 = 13.0;

/// Сколько места снизу занимает полоса.
pub(super) const HEIGHT: f32 = BUTTON_HEIGHT + SWITCH_SIZE.y + ROW_GAP * 3.0 + BOTTOM_GAP;

pub(super) fn show(
    ui: &mut Ui,
    words: &SelectedWords<'_>,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let mut ask = |action| actions.push(LibraryAction::Transcript(action));
    ui.spacing_mut().item_spacing.y = ROW_GAP;
    ui.add_space(ROW_GAP);
    ui.horizontal(|row| {
        let count = words.iter().count();
        let text = notices::selected_words(count, words.length());
        row.colored_label(config.theme.text_secondary, text);
        let MusicOnMontage::Present { is_kept } = state.transcript.music else {
            return;
        };
        row.with_layout(Layout::right_to_left(Align::Center), |row| {
            let enabled = Availability::enabled();
            let position = Selection::of(is_kept);
            let switch = toggle_switch_with(row, position, "Keep music", enabled, config);
            // Имя уже носит сам тумблер: подпись только нарисована.
            let color = config.theme.text_primary;
            let font = egui::FontId::proportional(LABEL_SIZE);
            let painter = row.painter();
            let text = painter.layout_no_wrap("Keep music".to_owned(), font, color);
            let (place, label) = row.allocate_exact_size(text.size(), egui::Sense::hover());
            row.painter().galley(place.min, text, color);
            let hint = "Music plays on uncut. Turn off to cut it together with the words.";
            if switch.on_hover_text(hint).clicked() {
                ask(TranscriptAction::ToggleKeepMusic);
            }
            label.on_hover_text(hint);
        });
    });
    ui.horizontal(|row| {
        row.spacing_mut().item_spacing.x = BUTTON_GAP;
        let mut button = |label, look, availability, hint| {
            let button = labelled_button(row, None, label, look, availability, config);
            button.on_hover_text(hint).clicked()
        };
        let enabled = Availability::enabled();
        if words.has_heard() {
            let hint = "Cuts these words out of the video (Delete)";
            if button("Cut", ButtonLook::Contrast, enabled, hint) {
                ask(TranscriptAction::Cut);
            }
        }
        if words.has_cut() {
            let hint = "Puts the crossed-out words back";
            if button("Restore", ButtonLook::Raised, enabled, hint) {
                ask(TranscriptAction::Restore);
            }
        }
        if words.correctable().is_some() {
            let hint = "Fixes the text, the video stays (double-click)";
            if button("Correct", ButtonLook::Raised, enabled, hint) {
                ask(TranscriptAction::Correct);
            }
        }
    });
}
