//! Запись голоса в плеере: кнопка, большой отсчёт поверх кадра и плашка идущей записи.
use crate::config::AppConfig;
use crate::state::voice::{MicrophoneSound, VoiceStage, VoiceView};
use crate::theme::fonts;
use crate::theme::shape::{ICON_BUTTON, SMALL_RADIUS, icon_in};
use crate::widgets::chrome::{draw_focus_ring, report_button_accessibility};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use egui::{Align2, Painter, Pos2, Rect, Sense, Ui, Vec2};

const COUNT_RADIUS: f32 = 46.0;
const COUNT_SIZE: f32 = 52.0;
const BADGE_SIZE: f32 = 12.0;
const BADGE_HEIGHT: f32 = 26.0;
const BADGE_TOP: f32 = 12.0;
const BADGE_INSET: f32 = 10.0;
const DOT_RADIUS: f32 = 4.0;
/// Сторона квадрата «стоп» на кнопке.
const STOP_SIDE: f32 = 9.0;

/// Кнопка с микрофоном; во время записи — «стоп» на акценте. Отдаёт `true` при нажатии.
pub(super) fn record_button(ui: &mut Ui, voice: Option<&VoiceView>, config: &AppConfig) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(ICON_BUTTON), Sense::click());
    let state = ControlState::of(&response, Selection::Normal, Availability::enabled());
    let radius = ICON_BUTTON / 2.0;
    let label = if voice.is_some() {
        let style = ControlStyle::accent(&config.theme);
        let painter = ui.painter();
        painter.circle_filled(rect.center(), radius, style.fill(state));
        let square = Rect::from_center_size(rect.center(), Vec2::splat(STOP_SIDE));
        painter.rect_filled(square, 1.0, style.text(state));
        "Stop recording"
    } else {
        let style = ControlStyle::ghost(&config.theme);
        let painter = ui.painter();
        painter.rect_filled(rect, SMALL_RADIUS, style.fill(state));
        let ink = config.theme.text_secondary;
        let square = Rect::from_center_size(rect.center(), Vec2::splat(icon_in(ICON_BUTTON)));
        draw_timeline_icon(painter, square, TimelineIconKind::Mic, ink);
        "Record voice"
    };
    draw_focus_ring(ui, rect, radius, state, config);
    report_button_accessibility(&response, Availability::enabled(), label);
    response
        .leads_to(&["voice.record", "voice.stop", "voice.add_take"])
        .on_hover_text(format!("{label} (R)"))
        .clicked()
}

/// Отсчёт посередине `stage` или плашка у его верхнего края.
pub(super) fn show_progress(
    painter: &Painter,
    stage: Rect,
    (voice, microphone_is_open): (Option<&VoiceView>, bool),
    config: &AppConfig,
) {
    let Some(voice) = voice else {
        if microphone_is_open {
            badge(painter, stage, "The microphone is still on…", config);
        }
        return;
    };
    match voice.stage {
        VoiceStage::Preparing => badge(painter, stage, "Turning on the microphone…", config),
        VoiceStage::Counting(left) => countdown(painter, stage.center(), left, config),
        // Пропажа важнее тишины: её ещё можно переговорить, если узнать сразу.
        VoiceStage::Recording(_) if !voice.lost.is_none() => {
            let lost = voice.lost.whole().as_secs_f64().max(0.01);
            let elapsed = minutes(voice.elapsed.as_secs_f64());
            let text = format!("Recording {elapsed} — {lost:.2} s lost");
            badge(painter, stage, &text, config);
        }
        VoiceStage::Recording(MicrophoneSound::Heard) => {
            let elapsed = format!("Recording {}", minutes(voice.elapsed.as_secs_f64()));
            badge(painter, stage, &elapsed, config);
        }
        VoiceStage::Recording(MicrophoneSound::Missing) => {
            badge(painter, stage, "No sound from the microphone", config);
        }
        VoiceStage::Saving if microphone_is_open => {
            badge(painter, stage, "Turning off the microphone…", config);
        }
        VoiceStage::Saving => badge(painter, stage, "Saving the recording…", config),
    }
}

fn countdown(painter: &Painter, center: Pos2, left: u32, config: &AppConfig) {
    let theme = &config.theme;
    painter.circle_filled(center, COUNT_RADIUS, theme.overlay_bg);
    let (text, ink) = (left.to_string(), theme.overlay_text);
    fonts::paint_strong(
        painter,
        center,
        Align2::CENTER_CENTER,
        &text,
        COUNT_SIZE,
        ink,
    );
}

fn badge(painter: &Painter, stage: Rect, text: &str, config: &AppConfig) {
    let theme = &config.theme;
    let font = egui::FontId::proportional(BADGE_SIZE);
    let galley = painter.layout_no_wrap(text.to_owned(), font, theme.overlay_text);
    let dot_room = 2.0 * DOT_RADIUS + 6.0;
    let width = galley.size().x + dot_room + 2.0 * BADGE_INSET;
    let center = Pos2::new(
        stage.center().x,
        stage.top() + BADGE_TOP + BADGE_HEIGHT / 2.0,
    );
    let plate = Rect::from_center_size(center, Vec2::new(width, BADGE_HEIGHT));
    painter.rect_filled(plate, BADGE_HEIGHT / 2.0, theme.overlay_bg);
    let dot = Pos2::new(plate.left() + BADGE_INSET + DOT_RADIUS, center.y);
    painter.circle_filled(dot, DOT_RADIUS, theme.accent);
    let left = plate.left() + BADGE_INSET + dot_room;
    let top = center.y - galley.size().y / 2.0;
    painter.galley(Pos2::new(left, top), galley, theme.overlay_text);
}

fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}
