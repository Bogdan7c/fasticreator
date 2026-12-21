//! Индикатор громкости: две полоски, левый и правый канал, в шкале децибел.

use crate::config::AppConfig;
use egui::{Color32, Rect, Sense, Ui, Vec2, WidgetInfo, WidgetType};

/// Размер индикатора в строке транспорта.
const SIZE: Vec2 = Vec2::new(56.0, 11.0);
/// Толщина одной полоски: между двумя остаётся просвет.
const BAR_HEIGHT: f32 = 4.5;
/// Тише этого уровня полоска пуста.
const FLOOR_DB: f32 = -60.0;
/// С этого уровня звук близок к искажению.
const LOUD_DB: f32 = -6.0;
/// На этом уровне и выше звук искажается.
const CLIP_DB: f32 = -0.1;
/// Цвета опасных уровней общие для всех редакторов: жёлтый и красный.
const LOUD_COLOR: Color32 = Color32::from_rgb(240, 200, 60);
const CLIP_COLOR: Color32 = Color32::from_rgb(235, 70, 60);

/// Показывает пиковые уровни каналов: 1.0 — предел цифрового звука.
pub fn level_meter(ui: &mut Ui, peaks: [f32; 2], config: &AppConfig) {
    let (rect, response) = ui.allocate_exact_size(SIZE, Sense::hover());
    let tops = [rect.top(), rect.bottom() - BAR_HEIGHT];
    for (peak, top) in peaks.into_iter().zip(tops) {
        let track =
            Rect::from_min_size(egui::pos2(rect.left(), top), Vec2::new(SIZE.x, BAR_HEIGHT));
        ui.painter().rect_filled(track, 1.0, config.theme.field_bg);
        let mut bar = track;
        bar.set_width(track.width() * filled_share(peak));
        ui.painter()
            .rect_filled(bar, 1.0, level_color(peak, config));
    }
    let louder = decibels(peaks[0].max(peaks[1]));
    let text = if louder <= FLOOR_DB {
        "Audio level: silence".to_owned()
    } else {
        format!("Audio level: {louder:.0} dB")
    };
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ProgressIndicator, true, &text));
    response.on_hover_text(text);
}

/// Пиковый уровень в децибелах; тишина упирается в нижнюю границу шкалы.
fn decibels(peak: f32) -> f32 {
    (20.0 * peak.max(f32::MIN_POSITIVE).log10()).max(FLOOR_DB)
}

/// Какая доля полоски закрашена.
fn filled_share(peak: f32) -> f32 {
    (1.0 - decibels(peak) / FLOOR_DB).clamp(0.0, 1.0)
}

fn level_color(peak: f32, config: &AppConfig) -> Color32 {
    match decibels(peak) {
        level if level >= CLIP_DB => CLIP_COLOR,
        level if level >= LOUD_DB => LOUD_COLOR,
        _ => config.theme.accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_goes_from_silence_to_the_digital_limit() {
        assert_eq!(filled_share(0.0), 0.0);
        assert_eq!(filled_share(1.0), 1.0);
        // −20 дБ — треть шкалы от её верха.
        assert!((filled_share(0.1) - 2.0 / 3.0).abs() < 1e-3);
        assert_eq!(filled_share(4.0), 1.0, "перегрузка не выходит за полоску");
    }

    #[test]
    fn dangerous_levels_change_colour() {
        let config = AppConfig::default();
        assert_eq!(level_color(0.1, &config), config.theme.accent);
        assert_eq!(level_color(0.7, &config), LOUD_COLOR);
        assert_eq!(level_color(1.0, &config), CLIP_COLOR);
    }
}
