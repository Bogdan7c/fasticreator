//! Авто-режим размеров панелей: как делится окно, пока пользователь не двигал кромки.
//!
//! Фиксированных ширин нет. Библиотека и превью берут доли свободной ширины,
//! инспектор получает остаток, верхняя зона берёт долю свободной высоты, таймлайн — остаток.
//! Здесь только числа: ни egui-панелей, ни состояния окна. Поэтому правило проверяется
//! тестами на конкретных размерах окна, а панели применяют готовый результат через
//! `PanelPlan`, не зная, откуда взялись эти размеры.
//!
//! Возвращаются **внешние** размеры панелей, то есть вместе с оправой (`PanelChrome`):
//! именно в них egui измеряет панель и именно их запоминает владелец настроек.

// Импортируем вектор: размер окна приходит парой чисел.
use egui::Vec2;

// Импортируем геометрию окна: доли авто-режима и оправу панелей.
use crate::config::LayoutConfig;

// Импортируем тип размеров панелей: результат расчёта — те же внешние размеры, что в плане.
use super::limits::PanelSizes;

/// Считает внешние размеры панелей для окна, которое пользователь ещё не настраивал.
///
/// Результат ещё не приведён к пределам: защиту центра и минимумы окна применяет
/// `PanelPlan::for_window`. Так правило «как делится окно» остаётся отдельно от правила
/// «центр не бывает нулевым» и не смешивается с ним.
pub fn auto_panel_sizes(window: Vec2, layout: &LayoutConfig) -> PanelSizes {
    // Оправа и доли берутся из конфига: ни одно число не зашито в код расчёта.
    let chrome = layout.panel_chrome;
    let shares = layout.auto_layout;

    // Свободная ширина: окно без двух отступов и двух зазоров между тремя колонками.
    let free_width = (window.x - 2.0 * chrome.window_inset - 2.0 * chrome.gutter_x).max(0.0);
    // Свободная высота верхней зоны и таймлайна: без шапки, нижнего отступа и зазора между ними.
    let free_height =
        (window.y - layout.top_bar_height - chrome.window_inset - chrome.gutter_y).max(0.0);

    // Граница по целому пикселю чёткая.
    let library_share_width = (shares.library_share * free_width).round();
    let preview_share_width = (shares.preview_share * free_width).round();
    // Инспектор забирает остаток после долей библиотеки и превью, а не собственную долю:
    // тогда округление долей не оставляет щели.
    let inspector_share_width = (free_width - library_share_width - preview_share_width).max(0.0);

    // Минимумы поверхностей в авто-режиме: на узком окне доли дают слишком мало.
    let library_surface = library_share_width.max(shares.library_min_surface);
    let inspector_surface = inspector_share_width.max(shares.inspector_min_surface);

    // Верхняя зона — доля свободной высоты; таймлайн получает всё, что осталось после неё,
    // служебной полосы и шапки. За служебную полосу платит только таймлайн: с ней и без неё
    // верхняя зона одинакова.
    let top_zone_height = (shares.top_zone_share * free_height).round();
    let timeline_outer =
        (window.y - layout.top_bar_height - layout.status_bar_height - top_zone_height).max(0.0);

    // Переводим ширины поверхностей во внешние: добавляем оправу панели.
    PanelSizes {
        library: library_surface + chrome.side_panel_extent(),
        inspector: inspector_surface + chrome.side_panel_extent(),
        timeline: timeline_outer,
    }
}

// Тесты чистого расчёта: окно не нужно, проверяем числа на нескольких размерах.
#[cfg(test)]
mod tests {
    // Импортируем расчёт и геометрию.
    use super::*;

    // Считаем размеры поверхностей (без оправы) для окна заданного размера.
    fn surfaces(width: f32, height: f32) -> (f32, f32, f32) {
        let layout = LayoutConfig::default();
        let sizes = auto_panel_sizes(Vec2::new(width, height), &layout);
        let extent = layout.panel_chrome.side_panel_extent();
        // Превью — это остаток окна после внешних размеров боковых панелей.
        let preview = width - sizes.library - sizes.inspector;
        (sizes.library - extent, preview, sizes.inspector - extent)
    }

    // Доли и минимумы дают эти ширины колонок на четырёх размерах окна.
    #[test]
    fn column_widths_follow_the_shares() {
        // (окно, (библиотека, превью, инспектор)).
        let expected_sizes = [
            ((1268.0, 650.0), (398.0, 470.0, 368.0)),
            ((1360.0, 780.0), (398.0, 562.0, 368.0)),
            ((1366.0, 768.0), (399.0, 564.0, 371.0)),
            ((1920.0, 1080.0), (565.0, 798.0, 525.0)),
        ];
        for ((width, height), expected) in expected_sizes {
            assert_eq!(surfaces(width, height), expected, "окно {width}×{height}");
        }
    }

    // Доля берётся от высоты без шапки, а служебную полосу оплачивает только таймлайн.
    #[test]
    fn top_zone_keeps_its_share_of_the_free_height() {
        let layout = LayoutConfig::default();
        // (окно, высота верхней зоны).
        let expected_sizes = [
            ((1268.0, 650.0), 321.0),
            ((1360.0, 780.0), 391.0),
            ((1366.0, 768.0), 385.0),
            ((1920.0, 1080.0), 554.0),
        ];
        for ((width, height), top_zone) in expected_sizes {
            let sizes = auto_panel_sizes(Vec2::new(width, height), &layout);
            // Верхняя зона — это всё, что не занято шапкой, служебной полосой и таймлайном.
            let actual = height - layout.top_bar_height - layout.status_bar_height - sizes.timeline;
            assert_eq!(actual, top_zone, "окно {width}×{height}");
        }
    }

    // Окно меньше суммы минимумов не даёт отрицательных размеров: защиту центра применяет план.
    #[test]
    fn tiny_window_never_yields_negative_sizes() {
        let sizes = auto_panel_sizes(Vec2::new(10.0, 10.0), &LayoutConfig::default());
        assert!(sizes.library >= 0.0 && sizes.inspector >= 0.0 && sizes.timeline >= 0.0);
    }
}
