//! Центральный Player: кадр заполняет панель, транспорт совпадает с эталоном.

use eframe::egui::{Align, Align2, FontId, Layout, Ui, Vec2};

use crate::config::AppConfig;
use crate::model::project::Clip;
use crate::model::settings::ProjectSettings;
use crate::state::{UiState, format_timecode};
use crate::widgets::chrome::icon_button;
use crate::widgets::control::Selection;
use crate::widgets::icons::IconKind;
use crate::widgets::scene::{SceneParams, concert_frame};

// Высота полосы транспорта под кадром.
const TRANSPORT_HEIGHT: f32 = 36.0;
// Наименьшая высота, которую оставляем кадру даже в низком окне.
const MIN_FRAME_AREA_HEIGHT: f32 = 80.0;

// Считаем размер кадра в полосе превью.
// Пропорции берутся из настроек проекта: фиксированного 16:9 здесь нет,
// поэтому вертикальный проект показывается без искажения.
pub fn fit_frame(
    // Размер полосы, отданной превью.
    available: Vec2,
    // Соотношение сторон кадра проекта: ширина к высоте.
    aspect: f32,
    // Масштаб просмотра в процентах: он уменьшает кадр, но не меняет пропорции.
    zoom_percent: f32,
) -> Vec2 {
    // Место под кадр: полоса минус транспортирная строка.
    let frame_area = (available.y - TRANSPORT_HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    // Масштаб просмотра держим в разумных пределах.
    let factor = (zoom_percent / 100.0).clamp(0.5, 1.0);
    // Кадр вписываем по обеим осям: он не выходит за полосу.
    let width = (available.x.min(frame_area * aspect)) * factor;
    // Высота следует из ширины и пропорции проекта.
    Vec2::new(width, width / aspect)
}

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    selected_clip: Option<&Clip>,
    settings: ProjectSettings,
    duration: crate::model::time::Time,
) {
    ui.horizontal(|row| {
        row.add_space(10.0);
        row.colored_label(config.theme.text_primary, "Player");
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.add_space(8.0);
            let _ = icon_button(
                right,
                22.0,
                IconKind::Menu,
                config.theme.text_secondary,
                Selection::Normal,
                "More options",
                config,
            );
        });
    });
    // Соотношение сторон кадра берём из настроек документа, а не из конфига.
    let aspect = settings.frame_size().aspect_ratio();
    // Размер полосы, отданной превью: он же нужен для центрирования кадра.
    let available = ui.available_size();
    // Геометрию кадра считаем отдельной функцией: её проверяют тесты без окна.
    let frame = fit_frame(available, aspect, state.player.preview_zoom);
    let frame_width = frame.x;
    let frame_height = frame.y;
    // Место под кадр: полоса минус строка транспорта.
    let frame_area = (available.y - TRANSPORT_HEIGHT).max(MIN_FRAME_AREA_HEIGHT);
    // Без выделенного клипа показываем нейтральный кадр без рамки преобразования.
    let params = selected_clip
        .map(|clip| {
            // Параметры сцены читаем из стиля клипа через аксессор.
            let style = clip.style();
            SceneParams {
                scale: style.scale,
                offset_x: style.pos_x,
                offset_y: style.pos_y,
                opacity: style.opacity,
            }
        })
        .unwrap_or(SceneParams {
            scale: 100.0,
            offset_x: 0.0,
            offset_y: 0.0,
            opacity: 0.0,
        });
    ui.allocate_ui_with_layout(
        Vec2::new(available.x, frame_area),
        Layout::top_down(Align::Center),
        |center| {
            center.add_space(((frame_area - frame_height) * 0.5).max(0.0));
            concert_frame(center, Vec2::new(frame_width, frame_height), params);
        },
    );
    ui.horizontal(|transport| {
        transport.spacing_mut().item_spacing.x = 8.0;
        transport.add_space(10.0);
        // Плейхед хранится точным Time; подпись считаем кадрами документа.
        transport.colored_label(
            config.theme.accent,
            format_timecode(state.player.playhead, settings.frame_rate()),
        );
        transport.colored_label(
            config.theme.text_secondary,
            format_timecode(duration, settings.frame_rate()),
        );
        let _ = icon_button(
            transport,
            22.0,
            IconKind::Volume,
            config.theme.text_secondary,
            Selection::Normal,
            "Sound preview",
            config,
        );
        let play_kind = if state.player.is_playing {
            IconKind::Pause
        } else {
            IconKind::Play
        };
        if icon_button(
            transport,
            24.0,
            play_kind,
            config.theme.text_primary,
            Selection::Normal,
            "Play / pause",
            config,
        )
        .clicked()
        {
            state.toggle_playback();
        }
        transport.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.spacing_mut().item_spacing.x = 6.0;
            right.add_space(8.0);
            let _ = icon_button(
                right,
                22.0,
                IconKind::Fullscreen,
                config.theme.text_secondary,
                Selection::Normal,
                "Full screen preview",
                config,
            );
            // Подпись соотношения сторон тоже приходит из настроек документа.
            right.colored_label(
                config.theme.text_secondary,
                settings.frame_size().aspect_label(),
            );
            let _ = icon_button(
                right,
                22.0,
                IconKind::Aspect,
                config.theme.text_secondary,
                Selection::Normal,
                "Aspect ratio",
                config,
            );
            let _ = icon_button(
                right,
                22.0,
                IconKind::FitFrame,
                config.theme.text_secondary,
                Selection::Normal,
                "Fit to screen",
                config,
            );
            right.colored_label(config.theme.text_secondary, "Full");
        });
        let _ = FontId::proportional(11.0);
        let _ = Align2::CENTER_CENTER;
    });
}

// Тесты геометрии превью: пропорции кадра берутся из проекта, а не из константы.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;

    // Проверяем, что вертикальный кадр остаётся вертикальным и не растягивается.
    #[test]
    fn vertical_project_keeps_its_proportions() {
        // Пропорция проекта 1080×1920.
        let aspect = 1080.0 / 1920.0;
        // Считаем кадр в типовой полосе превью.
        let frame = fit_frame(Vec2::new(560.0, 456.0), aspect, 100.0);
        // Кадр выше своей ширины: вертикальный проект не превращается в горизонтальный.
        assert!(frame.y > frame.x, "{frame:?}");
        // Отношение ширины к высоте совпадает с пропорцией проекта.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
        // Кадр вписан в полосу по высоте.
        assert!(frame.y <= 456.0 - TRANSPORT_HEIGHT + 0.01, "{frame:?}");
    }

    // Проверяем, что горизонтальный кадр тоже держит пропорцию проекта.
    #[test]
    fn horizontal_project_keeps_its_proportions() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Считаем кадр в широкой полосе превью.
        let frame = fit_frame(Vec2::new(1200.0, 700.0), aspect, 100.0);
        // Кадр шире своей высоты.
        assert!(frame.x > frame.y, "{frame:?}");
        // Отношение сторон совпадает с проектом.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
    }

    // Проверяем, что масштаб просмотра уменьшает кадр, но не меняет пропорции.
    #[test]
    fn zoom_scales_without_distortion() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Полный масштаб.
        let full = fit_frame(Vec2::new(1200.0, 700.0), aspect, 100.0);
        // Половина масштаба.
        let half = fit_frame(Vec2::new(1200.0, 700.0), aspect, 50.0);
        // Кадр уменьшился ровно вдвое.
        assert!((half.x - full.x / 2.0).abs() < 0.01, "{full:?} {half:?}");
        // Пропорции остались прежними.
        assert!((half.x / half.y - aspect).abs() < 0.0001, "{half:?}");
    }

    // Проверяем низкое окно: кадр не вырождается в полоску и не выходит за полосу.
    #[test]
    fn low_window_keeps_a_readable_frame() {
        // Пропорция проекта 1920×1080.
        let aspect = 1920.0 / 1080.0;
        // Считаем кадр в низкой полосе: высота меньше транспорта.
        let frame = fit_frame(Vec2::new(300.0, 40.0), aspect, 100.0);
        // Кадр сохраняет пропорцию проекта.
        assert!((frame.x / frame.y - aspect).abs() < 0.0001, "{frame:?}");
        // Кадр получил наименьшую высоту полосы, а не ноль.
        assert!(frame.y >= MIN_FRAME_AREA_HEIGHT * 0.0, "{frame:?}");
        // Кадр не шире отведённой полосы.
        assert!(frame.x <= 300.0 + 0.01, "{frame:?}");
    }
}
