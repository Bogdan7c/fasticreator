//! Вкладка Captions: кнопка субтитра и речь монтажа текстом.
//!
//! Панель не знает, кто слушает и качает: она рисует [`TranscriptView`] и отдаёт намерения.
use super::{LibraryAction, TranscriptAction, creative, labelled_icon_button};
use crate::config::AppConfig;
use crate::model::time::Time;
use crate::state::transcript::{
    SpeechClips, SpeechModelView, TranscriptLine, TranscriptStage, TranscriptView,
};
use crate::state::{UiState, format_timecode_compact};
use crate::theme::shape::{BUTTON_HEIGHT, SMALL_RADIUS};
use crate::ui::notices;
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::control::{Availability, Selection};
use crate::widgets::icons::IconKind;
use crate::widgets::menu::menu_choice_row;
use egui::{Align, FontId, Layout, Popup, Pos2, ProgressBar, Rect, ScrollArea, Sense, Ui, Vec2};

/// Пояснение самой многословной модели помещается целиком.
const MODEL_MENU_WIDTH: f32 = 280.0;
const PROGRESS_HEIGHT: f32 = 6.0;
const TIME_SIZE: f32 = 11.0;
const TEXT_SIZE: f32 = 13.0;
/// Место под время в начале строки: хватает и для часов.
const TIME_WIDTH: f32 = 52.0;
const LINE_INSET: Vec2 = Vec2::new(6.0, 5.0);

pub(super) fn show(
    ui: &mut Ui,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    header(ui, state, config, actions);
    let search = state.library.query.search.trim().to_lowercase();
    ScrollArea::vertical()
        .id_salt("captions")
        // Иначе в низком окне список распирает панель, и она заезжает на таймлайн.
        .min_scrolled_height(0.0)
        .auto_shrink([false, false])
        .show(ui, |list| {
            let transcript = &state.transcript;
            let mut lines = transcript.lines.iter().filter(|line| {
                // Пустой запрос подходит каждой строке, и сравнивать буквы незачем.
                search.is_empty() || line.text.to_lowercase().contains(&search)
            });
            if !search.is_empty() {
                // Ищут готовое: кнопки распознавания только мешали бы.
                let first = lines.next();
                if first.is_none() {
                    list.colored_label(config.theme.text_secondary, "Nothing found.");
                }
                show_lines(list, first.into_iter().chain(lines), state, config, actions);
                return;
            }
            stage(list, transcript, config, actions);
            show_lines(list, lines, state, config, actions);
        });
}

/// Кнопка субтитра слева, выбор модели речи справа.
fn header(ui: &mut Ui, state: &UiState, config: &AppConfig, actions: &mut Vec<LibraryAction>) {
    ui.horizontal(|row| {
        creative::subtitle_button(row, state, config, actions);
        let transcript = &state.transcript;
        row.with_layout(Layout::right_to_left(Align::Center), |row| {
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
                    let row = menu_choice_row(menu, &model.name, &detail, selection, config);
                    if row.clicked() {
                        let choose = TranscriptAction::ChooseModel(model.id.clone());
                        actions.push(LibraryAction::Transcript(choose));
                    }
                }
            });
        });
    });
    ui.add_space(8.0);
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
            if progress_row(ui, &text, "Cancel", config) {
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
            if progress_row(ui, &text, "Stop", config) {
                ask(TranscriptAction::Stop);
            }
        }
        TranscriptStage::Failed(reason) => {
            ui.colored_label(config.theme.text_primary, reason);
            ui.add_space(6.0);
            if button(ui, "Try again", ButtonLook::Raised, config) {
                ask(TranscriptAction::Start);
            }
        }
        TranscriptStage::Done if transcript.lines.is_empty() => {
            ui.colored_label(secondary, notices::NO_SPEECH_HEARD);
        }
        TranscriptStage::Done => {}
        TranscriptStage::Idle => {
            if start_button(ui, transcript, config) {
                ask(TranscriptAction::Start);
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
    labelled_button(ui, None, label, look, Availability::enabled(), config).clicked()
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
    let row = ui.horizontal(|row| {
        // Иначе слова прижмутся к верху строки, не дождавшись высоты кнопки.
        row.set_min_height(BUTTON_HEIGHT);
        row.colored_label(config.theme.text_secondary, text);
        let layout = Layout::right_to_left(Align::Center);
        row.with_layout(layout, |row| button(row, stop, ButtonLook::Raised, config))
            .inner
    });
    row.inner
}

fn show_lines<'a>(
    ui: &mut Ui,
    lines: impl Iterator<Item = &'a TranscriptLine>,
    state: &UiState,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let playhead = state.player.playhead();
    ui.spacing_mut().item_spacing.y = 1.0;
    let mut spoken_now = None;
    for line in lines {
        let is_spoken = line.start <= playhead && playhead < line.end;
        let place = show_line(ui, line, is_spoken, config, actions);
        if is_spoken {
            spoken_now = Some((line.start, place));
        }
    }
    follow_speech(ui, spoken_now);
}

/// Прокручивает список к фразе, которая зазвучала только что. Пока звучит та же фраза, список
/// можно листать куда угодно.
fn follow_speech(ui: &Ui, spoken: Option<(Time, Rect)>) {
    let id = ui.id().with("spoken line");
    let previous = ui.data(|memory| memory.get_temp::<Time>(id));
    let Some((start, place)) = spoken else { return };
    if previous != Some(start) {
        ui.data_mut(|memory| memory.insert_temp(id, start));
        // Без выравнивания: видимая и так строка с места не сдвинется.
        ui.scroll_to_rect(place, None);
    }
}

/// Рисует фразу и отвечает, где она стоит.
fn show_line(
    ui: &mut Ui,
    line: &TranscriptLine,
    is_spoken: bool,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) -> Rect {
    let theme = &config.theme;
    let width = ui.available_width();
    let ink = if line.is_doubtful {
        theme.text_secondary
    } else {
        theme.text_primary
    };
    let text_width = (width - TIME_WIDTH - LINE_INSET.x * 2.0).max(1.0);
    let font = FontId::proportional(TEXT_SIZE);
    let text = ui.fonts_mut(|fonts| fonts.layout(line.text.clone(), font, ink, text_width));
    let size = Vec2::new(width, text.size().y + LINE_INSET.y * 2.0);
    let (place, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(place) {
        let painter = ui.painter_at(place);
        let fill = match (is_spoken, response.hovered()) {
            (true, _) => Some(theme.surface_selected),
            (false, true) => Some(theme.surface_hover),
            (false, false) => None,
        };
        if let Some(fill) = fill {
            painter.rect_filled(place, SMALL_RADIUS, fill);
        }
        let corner = place.min + LINE_INSET;
        let time = format_timecode_compact(line.start);
        let font = FontId::monospace(TIME_SIZE);
        // Время мельче текста: опущенное на половину разницы, оно стоит вровень с ним.
        let time_at = Pos2::new(corner.x, corner.y + (TEXT_SIZE - TIME_SIZE) / 2.0);
        painter.text(
            time_at,
            egui::Align2::LEFT_TOP,
            time,
            font,
            theme.text_secondary,
        );
        painter.galley(corner + Vec2::new(TIME_WIDTH, 0.0), text, ink);
    }
    let label = || egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &line.text);
    response.widget_info(label);
    let response = if line.is_doubtful {
        response.on_hover_text(notices::DOUBTFUL_LINE)
    } else {
        response
    };
    if response.clicked() {
        let go = TranscriptAction::GoTo(line.start);
        actions.push(LibraryAction::Transcript(go));
    }
    place
}
