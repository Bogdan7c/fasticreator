//! Кнопки под распознанной речью: сделать субтитры и сохранить их файлом.
use crate::widgets::deed::LeadsTo as _;
use crate::{
    captions::CaptionLength,
    config::AppConfig,
    state::{UiState, transcript::TranscriptStage},
    ui::left_library::{GapsAction, LibraryAction, TranscriptAction},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::{Availability, Selection},
        menu::menu_choice_row,
    },
};
use egui::{Popup, Ui, Vec2};

/// Пояснение самого длинного выбора помещается целиком.
const MENU_WIDTH: f32 = 280.0;
const BUTTON_GAP: f32 = 8.0;

pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let transcript = &state.transcript;
    let subtitles = transcript.subtitles;
    if transcript.lines.is_empty() && !subtitles.any {
        return;
    }
    let mut ask = |action| actions.push(LibraryAction::Transcript(action));
    // В узкой панели кнопки переходят на новую строку.
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(BUTTON_GAP);
        if !transcript.lines.is_empty() {
            let listening = matches!(transcript.stage, TranscriptStage::Listening(_));
            let ready = if listening {
                Availability::disabled("Wait until the speech is transcribed.")
            } else {
                Availability::enabled()
            };
            let (label, hint) = if subtitles.made_from_speech {
                (
                    "Recreate captions",
                    "Replaces the captions made from speech. Their look stays.",
                )
            } else {
                (
                    "Create captions",
                    "Puts the speech on the timeline as captions.",
                )
            };
            // Речь уже услышана: теперь главное действие вкладки — это.
            let look = match transcript.stage {
                TranscriptStage::Done if !subtitles.made_from_speech => ButtonLook::Contrast,
                _ => ButtonLook::Raised,
            };
            let button = labelled_button(row, None, label, look, ready, config);
            let button = button.on_hover_text(hint);
            Popup::menu(&button).show(|menu| {
                menu.set_min_width(MENU_WIDTH);
                for length in CaptionLength::ALL {
                    let usual = Selection::of(length == subtitles.length);
                    let choice =
                        menu_choice_row(menu, length.label(), length.about(), usual, config);
                    let create = TranscriptAction::CreateCaptions(length);
                    if choice.leads_to(create.leads_to()).clicked() {
                        ask(create);
                    }
                }
            });
        }
        if subtitles.any {
            let save = labelled_button(
                row,
                None,
                "Export SRT",
                ButtonLook::Raised,
                Availability::enabled(),
                config,
            );
            let save = save.on_hover_text("Saves all subtitles as a file for video hosting.");
            if save.leads_to(&["captions.export"]).clicked() {
                ask(TranscriptAction::ExportSubtitles);
            }
        }
        // Без мест слов пауз не найти.
        let has_words = transcript.lines.iter().any(|line| !line.words.is_empty());
        if has_words {
            let enabled = Availability::enabled();
            let open = labelled_button(row, None, "Pauses", ButtonLook::Raised, enabled, config);
            let open = open.on_hover_text("Finds long pauses and shortens them all at once.");
            if open.clicked() {
                ask(TranscriptAction::Gaps(GapsAction::Open));
            }
        }
    });
    ui.add_space(8.0);
}
