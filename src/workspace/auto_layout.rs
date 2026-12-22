//! Авто-режим размеров панелей: как делится окно, пока пользователь не двигал кромки.
//!
//! Эталон не хранит фиксированных ширин. Библиотека и превью берут доли свободной ширины,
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
/// `PanelPlan::for_window`. Так правило «как делит окно эталон» остаётся отдельно от правила
/// «центр не бывает нулевым» и не смешивается с ним.
pub fn auto_panel_sizes(window: Vec2, layout: &LayoutConfig) -> PanelSizes {
    // Оправа и доли берутся из конфига: ни одного числа эталона не зашито в код расчёта.
    let chrome = layout.panel_chrome;
    let shares = layout.auto_layout;

    // Свободная ширина: окно без двух отступов и двух зазоров между тремя колонками.
    let free_width = (window.x - 2.0 * chrome.window_inset - 2.0 * chrome.gutter_x).max(0.0);
    // Свободная высота верхней зоны и таймлайна: без шапки, нижнего отступа и зазора между ними.
    let free_height =
        (window.y - layout.top_bar_height - chrome.window_inset - chrome.gutter_y).max(0.0);

    // Округляем до целого пикселя: эталон задаёт границы по целым физическим пикселям.
    let library_share_width = (shares.library_share * free_width).round();
    let preview_share_width = (shares.preview_share * free_width).round();
    // Инспектор забирает остаток после долей библиотеки и превью, а не собственную долю:
    // по замерам именно так сходятся все четыре размера окна.
    let inspector_share_width = (free_width - library_share_width - preview_share_width).max(0.0);

    // Минимумы поверхностей в авто-режиме: на узком окне (1268) доли дают меньше, чем эталон.
    let library_surface = library_share_width.max(shares.library_min_surface);
    let inspector_surface = inspector_share_width.max(shares.inspector_min_surface);

    // Верхняя зона — доля свободной высоты; таймлайн получает всё, что осталось после неё,
    // служебной полосы и шапки. Служебной полосы в эталоне нет: это намеренное отличие,
    // и платит за неё только таймлайн, а границы верхней зоны остаются как у эталона.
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

// Тесты чистого расчёта: окно не нужно, проверяем числа на измеренных размерах эталона.
#[cfg(test)]
mod tests {
    // Импортируем расчёт и геометрию.
    use super::*;

    // Считаем размеры поверхностей (без оправы) для окна заданного размера.
    fn surfaces(width: f32, height: f32) -> (f32, f32, f32) {
        // Геометрия по умолчанию повторяет эталон.
        let layout = LayoutConfig::default();
        let sizes = auto_panel_sizes(Vec2::new(width, height), &layout);
        let extent = layout.panel_chrome.side_panel_extent();
        // Превью — это остаток окна после внешних размеров боковых панелей.
        let preview = width - sizes.library - sizes.inspector;
        (sizes.library - extent, preview, sizes.inspector - extent)
    }

    // Ширины колонок совпадают с замерами эталона на четырёх размерах окна.
    #[test]
    fn column_widths_match_reference_measurements() {
        // (окно, библиотека, превью, инспектор) — из docs/ui-parity-measurements.md.
        let measured = [
            ((1268.0, 650.0), (398.0, 470.0, 368.0)),
            ((1360.0, 780.0), (398.0, 562.0, 368.0)),
            ((1366.0, 768.0), (399.0, 564.0, 371.0)),
            ((1920.0, 1080.0), (565.0, 798.0, 525.0)),
        ];
        for ((width, height), expected) in measured {
            assert_eq!(surfaces(width, height), expected, "окно {width}×{height}");
        }
    }

    // Доля верхней зоны взята у эталона, а шапка у нас выше: на неё убывает свободная высота.
    // Служебную полосу по-прежнему оплачивает только таймлайн.
    #[test]
    fn top_zone_keeps_its_share_of_the_free_height() {
        // Геометрия по умолчанию повторяет эталон.
        let layout = LayoutConfig::default();
        // (окно, высота верхней зоны).
        let measured = [
            ((1268.0, 650.0), 321.0),
            ((1360.0, 780.0), 391.0),
            ((1366.0, 768.0), 385.0),
            ((1920.0, 1080.0), 554.0),
        ];
        for ((width, height), top_zone) in measured {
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
