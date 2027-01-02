//! Запись голоса в плеере: кнопка, большой отсчёт поверх кадра и плашка идущей записи.
use crate::config::AppConfig;
use crate::state::voice::{DrawnProgram, MicrophoneSound, VoiceStage, VoiceView};
use crate::theme::fonts;
use crate::theme::shape::{ICON_BUTTON, SMALL_RADIUS, icon_in};
use crate::ui::notices;
use crate::widgets::chrome::{draw_focus_ring, report_button_accessibility};
use crate::widgets::control::{Availability, ControlState, ControlStyle, Selection};
use crate::widgets::deed::LeadsTo as _;
use crate::widgets::timeline_icons::{TimelineIconKind, draw_timeline_icon};
use egui::{Align2, Painter, Pos2, Rect, Sense, Ui, Vec2};
use media_engine::recording::MicrophoneSign;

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

/// Отсчёт посередине `stage` и плашка у его верхнего края. Просила программа — на плашке её имя, и ответ говорит, каким его нарисовали.
pub(super) fn show_progress(
    painter: &Painter,
    stage: Rect,
    (voice, microphone): (Option<&VoiceView>, MicrophoneSign),
    config: &AppConfig,
) -> Option<DrawnProgram> {
    let Some(voice) = voice else {
        match microphone {
            MicrophoneSign::Off => {}
            MicrophoneSign::On => {
                badge(painter, stage, notices::MICROPHONE_STILL_ON, config);
            }
            MicrophoneSign::DoesNotAnswer => {
                badge(painter, stage, notices::MICROPHONE_UNANSWERED, config);
            }
        }
        return None;
    };
    if let VoiceStage::Counting(left) = voice.stage {
        countdown(painter, stage.center(), left, config);
    }
    let words = words(voice, microphone.is_lit());
    if let Some(program) = &voice.program {
        return Some(badge(
            painter,
            stage,
            &format!("{program}: {words}"),
            config,
        ));
    }
    // Свой отсчёт человек начал сам, и цифр ему довольно.
    if !matches!(voice.stage, VoiceStage::Counting(_)) {
        badge(painter, stage, &words, config);
    }
    None
}

/// Что сейчас с записью. Слушают ли человека, судят по устройству: право могли забрать, и микрофон закрылся раньше, чем запись узнала об этом.
fn words(voice: &VoiceView, microphone_is_open: bool) -> String {
    match voice.stage {
        VoiceStage::Preparing => "Turning on the microphone…".to_owned(),
        VoiceStage::Counting(_) if !microphone_is_open => "The microphone is off".to_owned(),
        VoiceStage::Recording(_) if !microphone_is_open => "Saving the recording…".to_owned(),
        VoiceStage::Counting(_) => "The microphone is on".to_owned(),
        // Пропажа важнее тишины: её ещё можно переговорить, если узнать сразу.
        VoiceStage::Recording(_) if !voice.lost.is_none() => {
            let lost = voice.lost.whole().as_secs_f64().max(0.01);
            let elapsed = minutes(voice.elapsed.as_secs_f64());
            format!("Recording {elapsed} — {lost:.2} s lost")
        }
        VoiceStage::Recording(MicrophoneSound::Heard) => {
            format!("Recording {}", minutes(voice.elapsed.as_secs_f64()))
        }
        VoiceStage::Recording(MicrophoneSound::Missing) => {
            "No sound from the microphone".to_owned()
        }
        VoiceStage::Saving if microphone_is_open => "Turning off the microphone…".to_owned(),
        VoiceStage::Saving => "Saving the recording…".to_owned(),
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

/// Длинные слова переносит, а не обрезает: на плашке бывает имя программы, а по нему человек решает, пускать ли её к микрофону.
fn badge(painter: &Painter, stage: Rect, text: &str, config: &AppConfig) -> DrawnProgram {
    let theme = &config.theme;
    let font = egui::FontId::proportional(BADGE_SIZE);
    let dot_room = 2.0 * DOT_RADIUS + 6.0;
    let margins = dot_room + 2.0 * BADGE_INSET;
    let room = (stage.width() - margins).max(0.0);
    let galley = painter.layout(text.to_owned(), font, theme.overlay_text, room);
    let height = BADGE_HEIGHT.max(galley.size().y + BADGE_INSET);
    let top = Pos2::new(stage.center().x, stage.top() + BADGE_TOP + height / 2.0);
    let plate = Rect::from_center_size(top, Vec2::new(galley.size().x + margins, height));
    painter.rect_filled(plate, BADGE_HEIGHT / 2.0, theme.overlay_bg);
    let dot = Pos2::new(plate.left() + BADGE_INSET + DOT_RADIUS, plate.center().y);
    painter.circle_filled(dot, DOT_RADIUS, theme.accent);
    let at = Pos2::new(
        plate.left() + BADGE_INSET + dot_room,
        plate.center().y - galley.size().y / 2.0,
    );
    // Судят по самим буквам, какими их разложил шрифт: тема, масштаб и язык здесь ни при чём.
    let visible = stage.intersect(painter.clip_rect());
    let has_every_letter = !galley.elided && galley.text() == text;
    let is_whole = has_every_letter
        && galley.rows.iter().all(|row| {
            let row = row.rect().translate(at.to_vec2());
            visible.contains_rect(row)
        });
    painter.galley(at, galley, theme.overlay_text);
    DrawnProgram {
        layer: painter.layer_id(),
        plate,
        is_whole,
    }
}

fn minutes(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::time::Time,
        theme::{AppTheme, ThemeMode},
    };
    use egui::{Area, Context, Order, RawInput, pos2, vec2};

    const ROOMY: Vec2 = vec2(900.0, 600.0);

    struct Shown {
        is_whole: bool,
        is_uncovered: bool,
    }

    /// Рисует плашку записи этой программы, а поверх — что скажут.
    fn shown(
        name: &str,
        stage: Vec2,
        (config, scale): (&AppConfig, f32),
        above: impl Fn(&Ui),
    ) -> Shown {
        let context = Context::default();
        crate::theme::fonts::install(&context);
        context.set_zoom_factor(scale);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            ..RawInput::default()
        };
        let view = VoiceView::preparing(Time::ZERO, Some(name.into()));
        let mut drawn = None;
        // Первый кадр egui примеряется к размерам окон, масштаб тоже встаёт со второго.
        for _ in 0..3 {
            let mut output = context.run_ui(input.clone(), |ui| {
                let stage = Rect::from_min_size(Pos2::ZERO, stage);
                let painter = ui.painter().with_clip_rect(stage);
                drawn = show_progress(&painter, stage, (Some(&view), MicrophoneSign::Off), config);
                above(ui);
            });
            output.textures_delta.clear();
        }
        let drawn = drawn.unwrap();
        Shown {
            is_whole: drawn.is_whole,
            is_uncovered: drawn.is_uncovered(&context),
        }
    }

    /// Длинное имя переносят, и видно его целиком при любой теме и любом масштабе. Не поместилось и так — об этом сказано, а не промолчано.
    #[test]
    fn a_name_is_whole_when_every_letter_of_it_is_there() {
        let nothing = |_: &Ui| {};
        let longest = "Wide Words ".repeat(6);
        let solid = "W".repeat(60);
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let config = AppConfig {
                theme: AppTheme::of(mode),
                ..AppConfig::default()
            };
            for scale in [0.75, 1.0, 2.0] {
                for name in ["Helper", "Помощник", longest.as_str(), solid.as_str()] {
                    for stage in [ROOMY, vec2(240.0, 200.0)] {
                        let shown = shown(name, stage, (&config, scale), nothing);
                        assert!(shown.is_whole, "{name} при {scale} в {stage:?}");
                    }
                }
                for stage in [vec2(900.0, 20.0), vec2(40.0, 60.0)] {
                    let shown = shown(&solid, stage, (&config, scale), nothing);
                    assert!(!shown.is_whole, "{scale} в {stage:?}");
                }
            }
        }
    }

    /// Имя нарисовано, а сверху легло окно или вопрос: человек его не видит. Окно рядом ему не мешает.
    #[test]
    fn a_covered_name_is_not_seen() {
        let config = AppConfig::default();
        let seen = |above: &dyn Fn(&Ui)| {
            let shown = shown("Helper", ROOMY, (&config, 1.0), above);
            assert!(shown.is_whole);
            shown.is_uncovered
        };
        let area_at = |ui: &Ui, at: Pos2, size: Vec2| {
            // Подсказку мышью не тронуть, а буквы под ней не видны точно так же.
            let area = Area::new("above".into()).interactable(false);
            area.order(Order::Foreground)
                .fixed_pos(at)
                .show(ui.ctx(), |ui| {
                    ui.allocate_space(size);
                });
        };
        let window_at = |ui: &Ui, at: Pos2| area_at(ui, at, vec2(300.0, 60.0));
        assert!(seen(&|_| {}));
        assert!(seen(&|ui| window_at(ui, pos2(20.0, 400.0))));
        assert!(!seen(&|ui| window_at(ui, pos2(300.0, 0.0))));
        // Заслонило одну букву — имя уже не то.
        let letter = pos2(ROOMY.x / 2.0 - 60.0, BADGE_TOP + 4.0);
        assert!(!seen(&|ui| area_at(ui, letter, vec2(8.0, 8.0))));
        assert!(!seen(&|ui| {
            egui::Modal::new("question".into()).show(ui.ctx(), |ui| ui.label("?"));
        }));
    }
}
