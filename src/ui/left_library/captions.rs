//! Вкладка Captions: кнопка субтитра и речь монтажа текстом.
//!
//! Панель не знает, кто слушает и качает: она рисует [`TranscriptView`] и отдаёт намерения.
mod correcting;
mod dressing;
mod gaps;
mod lines;
mod making;
mod music;
mod selected;

use super::{LibraryAction, TranscriptAction, creative, labelled_icon_button, labelled_icon_width};
use crate::config::AppConfig;
use crate::spoken::TranscriptLine;
use crate::state::UiState;
use crate::state::transcript::{SpeechClips, SpeechModelView, TranscriptStage, TranscriptView};
use crate::theme::shape::BUTTON_HEIGHT;
use crate::ui::notices;
use crate::widgets::button::{ButtonLook, button_width, fitting_button};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::deed::{self, LeadsTo as _};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_choice_row;
use egui::{Align, Id, Layout, Popup, ProgressBar, ScrollArea, Ui};
use lines::Shown;

/// Пояснение самой многословной модели помещается целиком.
const MODEL_MENU_WIDTH: f32 = 280.0;
const PROGRESS_HEIGHT: f32 = 6.0;
/// Поле под полосой у нижнего края.
const BAR_GAP: f32 = 8.0;

pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    header(ui, state, config, actions);
    let search = state.library.query.search.trim().to_lowercase();
    let selected = state.speech_selection.words(&state.transcript.lines);
    let gaps = state.transcript.gaps.as_ref();
    // Полоса снизу не сдвигает строк: по ним ещё щёлкают.
    let usual = match (gaps, &selected) {
        (Some(_), _) => gaps::HEIGHT,
        (None, Some(_)) => selected::HEIGHT,
        (None, None) => 0.0,
    };
    // В узкой панели строки полосы переносятся и она выше обычной. Высоту знают только после рисования, поэтому берут
    // ту, что вышла кадр назад.
    let seen = ui.id().with(("captions bar", gaps.is_some()));
    let bar = ui.data(|data| data.get_temp::<f32>(seen));
    let bar = bar.map_or(
        usual,
        |seen| if usual > 0.0 { seen.max(usual) } else { 0.0 },
    );
    let height = (ui.available_height() - bar).max(0.0);
    ScrollArea::vertical()
        .max_height(height)
        .id_salt("captions")
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |list| {
            let transcript = &state.transcript;
            let lines = transcript.lines.iter().enumerate();
            let mut lines = lines.filter(|(_, line)| is_found(line, &search));
            if !search.is_empty() {
                // Ищут готовое: кнопки распознавания только мешали бы.
                let first = lines.next();
                if first.is_none() {
                    list.colored_label(config.theme.text_secondary, "Nothing found.");
                }
                let found = first.into_iter().chain(lines);
                lines::show(list, found, Shown::Found, state, config, actions);
                return;
            }
            stage(list, transcript, config, actions);
            // Пока укорачивают паузы, место нужно самому тексту.
            if gaps.is_none() {
                making::show(list, state, config, actions);
            }
            lines::show(list, lines, Shown::All, state, config, actions);
        });
    let top = ui.min_rect().bottom();
    if let Some(gaps) = gaps {
        gaps::show(ui, gaps, state, config, actions);
    } else if let Some(words) = selected {
        selected::show(ui, &words, state, config, actions);
    }
    remember_height(ui, seen, ui.min_rect().bottom() - top + BAR_GAP);
}

/// Запоминает высоту полосы для следующего кадра и просит его, если она изменилась.
fn remember_height(ui: &Ui, seen: Id, height: f32) {
    let before = ui.data(|data| data.get_temp::<f32>(seen));
    if before != Some(height) {
        ui.data_mut(|data| data.insert_temp(seen, height));
        ui.ctx().request_repaint();
    }
}

/// Все ли выбранные слова на экране. Поиск оставляет только найденные фразы.
pub(super) fn shows_chosen_words(state: &UiState) -> bool {
    let lines = &state.transcript.lines;
    let search = state.library.query.search.trim().to_lowercase();
    let words = state.speech_selection.words(lines);
    words.is_some_and(|words| words.lines().iter().all(|line| is_found(line, &search)))
}

fn is_found(line: &TranscriptLine, search: &str) -> bool {
    // Пустой запрос подходит каждой строке, и сравнивать буквы незачем.
    search.is_empty() || line.text.to_lowercase().contains(search)
}

/// Кнопка субтитра слева, выбор модели речи справа. Не помещаются рядом — выбор уходит на свою строку.
fn header(ui: &mut Ui, state: &UiState, config: &AppConfig, actions: &mut Vec<LibraryAction>) {
    let transcript = &state.transcript;
    let chosen = transcript.models.get(transcript.chosen);
    let needed = chosen.map(|chosen| labelled_icon_width(ui, &chosen.name, config));
    let fits = ui.horizontal(|row| {
        creative::subtitle_button(row, state, config, actions);
        let fits = needed.is_none_or(|needed| row.available_width() >= needed);
        if fits {
            row.with_layout(Layout::right_to_left(Align::Center), |row| {
                model_choice(row, transcript, config, actions);
            });
        }
        fits
    });
    if !fits.inner {
        ui.horizontal(|row| model_choice(row, transcript, config, actions));
    }
    ui.add_space(8.0);
}

/// Кнопка с именем модели речи и меню выбора.
fn model_choice(
    row: &mut Ui,
    transcript: &TranscriptView,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let Some(chosen) = transcript.models.get(transcript.chosen) else {
        return;
    };
    let button = labelled_icon_button(row, IconKind::MoveDown, &chosen.name, config)
        .on_hover_text("Speech model");
    Popup::menu(&button).show(|menu| {
        menu.set_min_width(MODEL_MENU_WIDTH);
        for (index, model) in transcript.models.iter().enumerate() {
            let selection = Selection::of(index == transcript.chosen);
            let detail = model_detail(model);
            // Модель выбирает только владелец, но идущее распознавание ради неё останавливают.
            let row = menu_choice_row(menu, &model.name, &detail, selection, config)
                .leads_to(&["speech.stop"]);
            if row.clicked() {
                let choose = TranscriptAction::ChooseModel(model.id.clone());
                actions.push(LibraryAction::Transcript(choose));
            }
        }
    });
}

/// Чем модель хороша и во что обойдётся.
fn model_detail(model: &SpeechModelView) -> String {
    let price = if model.is_ready() {
        "downloaded".to_owned()
    } else {
        notices::size_text(model.missing_bytes)
    };
    format!("{} · {price}", model.about)
}

/// Что происходит и что с этим можно сделать.
fn stage(
    ui: &mut Ui,
    transcript: &TranscriptView,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let secondary = config.theme.text_secondary;
    let nothing_to_hear = match transcript.clips {
        SpeechClips::Present => None,
        SpeechClips::OnlyMusic => Some(notices::ONLY_MUSIC),
        SpeechClips::Absent => Some(notices::NO_SPEECH_CLIPS),
    };
    let is_calm = matches!(
        transcript.stage,
        TranscriptStage::Idle | TranscriptStage::Done
    );
    if let Some(reason) = nothing_to_hear.filter(|_| is_calm) {
        ui.colored_label(secondary, notices::SPEECH_ABOUT);
        ui.add_space(6.0);
        ui.colored_label(secondary, reason);
        return;
    }
    let mut ask = |action| actions.push(LibraryAction::Transcript(action));
    match &transcript.stage {
        TranscriptStage::Downloading { done, total } => {
            let share = *done as f32 / (*total).max(1) as f32;
            progress_bar(ui, share, config);
            let text = if done >= total {
                notices::CHECKING_MODEL.to_owned()
            } else {
                notices::downloaded_text(*done, *total)
            };
            if deed::leading(ui, &["speech.stop"], |ui| {
                progress_row(ui, &text, "Cancel", config)
            }) {
                ask(TranscriptAction::Stop);
            }
        }
        TranscriptStage::Listening(share) => {
            progress_bar(ui, *share, config);
            // Большая модель поднимается с диска несколько секунд: ноль процентов выглядел бы
            // зависшим.
            let text = if *share > 0.0 {
                format!("Transcribing: {:.0}%", (share * 100.0).floor())
            } else {
                notices::STARTING_MODEL.to_owned()
            };
            if deed::leading(ui, &["speech.stop"], |ui| {
                progress_row(ui, &text, "Stop", config)
            }) {
                ask(TranscriptAction::Stop);
            }
        }
        TranscriptStage::Failed(reason) => {
            ui.colored_label(config.theme.text_primary, reason);
            ui.add_space(6.0);
            let start = TranscriptAction::Start;
            let is_pressed = deed::leading(ui, start.leads_to(), |ui| {
                button(ui, "Try again", ButtonLook::Raised, config)
            });
            if is_pressed {
                ask(start);
            }
        }
        TranscriptStage::Done if transcript.lines.is_empty() => {
            ui.colored_label(secondary, notices::NO_SPEECH_HEARD);
        }
        TranscriptStage::Done => {}
        TranscriptStage::Idle => {
            let start = TranscriptAction::Start;
            let is_pressed = deed::leading(ui, start.leads_to(), |ui| {
                start_button(ui, transcript, config)
            });
            if is_pressed {
                ask(start);
            }
        }
    }
    ui.add_space(8.0);
}

/// Приглашение перевести речь в текст.
fn start_button(ui: &mut Ui, transcript: &TranscriptView, config: &AppConfig) -> bool {
    let secondary = config.theme.text_secondary;
    let model = transcript.models.get(transcript.chosen);
    let missing = model.map_or(0, |model| model.missing_bytes);
    if transcript.lines.is_empty() {
        ui.colored_label(secondary, notices::SPEECH_ABOUT);
        ui.add_space(6.0);
    }
    let lacks_only_words = model.is_some_and(|model| model.lacks_only_words);
    if missing > 0 {
        let text = if lacks_only_words {
            notices::word_model_downloads_once(missing)
        } else {
            notices::model_downloads_once(missing)
        };
        ui.colored_label(secondary, text);
        ui.add_space(6.0);
    }
    let label = match (missing, transcript.lines.is_empty()) {
        (0, true) => "Transcribe",
        (0, false) => "Transcribe the rest",
        _ if model.is_some_and(|model| model.is_partial) => "Resume download",
        _ if lacks_only_words => "Download and find words",
        _ => "Download and transcribe",
    };
    button(ui, label, ButtonLook::Contrast, config)
}

fn button(ui: &mut Ui, label: &str, look: ButtonLook, config: &AppConfig) -> bool {
    fitting_button(ui, label, look, Availability::enabled(), config).clicked()
}

fn progress_bar(ui: &mut Ui, share: f32, config: &AppConfig) {
    let bar = ProgressBar::new(share)
        .desired_width(ui.available_width())
        .desired_height(PROGRESS_HEIGHT)
        .fill(config.theme.contrast);
    ui.add(bar);
}

/// Слова о ходе работы и кнопка, которая её прекращает. Отвечает, нажата ли кнопка.
fn progress_row(ui: &mut Ui, text: &str, stop: &str, config: &AppConfig) -> bool {
    let needed = button_width(ui, stop);
    let row = ui.horizontal(|row| {
        // Иначе слова прижмутся к верху строки, не дождавшись высоты кнопки.
        row.set_min_height(BUTTON_HEIGHT);
        row.colored_label(config.theme.text_secondary, text);
        (row.available_width() >= needed).then(|| {
            let layout = Layout::right_to_left(Align::Center);
            row.with_layout(layout, |row| button(row, stop, ButtonLook::Raised, config))
                .inner
        })
    });
    // Не поместилась рядом со словами — стоит под ними.
    row.inner
        .unwrap_or_else(|| button(ui, stop, ButtonLook::Raised, config))
}
