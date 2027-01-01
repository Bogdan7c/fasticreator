//! Оправа панелей окна: отступы от края, зазоры между панелями и скруглённые углы.
//!
//! Модуль только переводит токены `PanelChrome` в то, что понимает egui (целые `Margin`,
//! прямоугольники поверхностей, маски углов). Размеры панелей он не считает: их владелец —
//! `workspace`, а сборкой кадра по-прежнему занимается `layout`. Зазор между панелями
//! принадлежит рамке панели (`Frame::outer_margin`), поэтому ручка изменения размера лежит
//! внутри зазора, а не на поверхности панели.

// Импортируем прямоугольник, отступ, цвет и интерфейс egui.
use egui::{Color32, Margin, Rect, Stroke, StrokeKind, Ui, UiBuilder};

// Импортируем токены оправы: числа живут в конфиге, а не здесь.
use crate::config::PanelChrome;
use crate::workspace::PanelId;
// Импортируем painter углов: он общий для всех панелей.
use fasticreator_ui::panel_surface::paint_corner_masks;

/// Рисует содержимое боковой панели на отведённом ей месте. Что бы оно ни занимало, панель шире не станет: ширину
/// меняет только человек. Без этого egui запомнил бы за панелью ширину самой длинной надписи.
pub(super) fn contained<R>(ui: &mut Ui, name: &str, show: impl FnOnce(&mut Ui) -> R) -> R {
    let place = ui.max_rect();
    // Без этого egui измерил бы панель по содержимому и сжал её.
    ui.take_available_space();
    // Дочернее место не сообщает родителю, сколько заняло.
    let mut content = ui.new_child(UiBuilder::new().id_salt(name).max_rect(place));
    content.shrink_clip_rect(place);
    show(&mut content)
}

/// Внешние отступы рамок трёх панелей, выведенные из токенов оправы.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelMargins {
    /// Отступ окна слева и зазор справа: библиотека граничит с краем окна и с превью.
    pub library: Margin,
    /// Зазор слева и отступ окна справа: инспектор граничит с превью и с краем окна.
    pub inspector: Margin,
    /// Отступ окна по бокам и зазор сверху: таймлайн граничит с краями окна и верхней зоной.
    pub timeline: Margin,
}

impl PanelMargins {
    /// Отступы превью: место скрытого соседа у края окна занимает оно само.
    pub fn center(&self, is_shown: impl Fn(PanelId) -> bool) -> Margin {
        let edge = |neighbor: PanelId, inset: i8| if is_shown(neighbor) { 0 } else { inset };
        Margin {
            left: edge(PanelId::Library, self.library.left),
            right: edge(PanelId::Inspector, self.inspector.right),
            top: 0,
            bottom: 0,
        }
    }

    /// Отступы таймлайна: рядом с инспектором зазор справа уже есть, без него справа край окна.
    pub fn timeline_beside(&self, is_shown: impl Fn(PanelId) -> bool) -> Margin {
        let right = if is_shown(PanelId::Inspector) {
            0
        } else {
            self.timeline.right
        };
        Margin {
            right,
            ..self.timeline
        }
    }

    /// Собираем отступы из токенов оправы.
    pub fn from_chrome(chrome: &PanelChrome) -> Self {
        Self {
            // Сверху и снизу у библиотеки отступа нет: вертикальный зазор принадлежит таймлайну.
            library: Margin {
                left: margin_units(chrome.window_inset),
                right: margin_units(chrome.gutter_x),
                top: 0,
                bottom: 0,
            },
            // Зеркально библиотеке: зазор со стороны превью, отступ со стороны края окна.
            inspector: Margin {
                left: margin_units(chrome.gutter_x),
                right: margin_units(chrome.window_inset),
                top: 0,
                bottom: 0,
            },
            // Снизу у таймлайна отступа нет: под ним служебная полоса цвета фона окна.
            timeline: Margin {
                left: margin_units(chrome.window_inset),
                right: margin_units(chrome.window_inset),
                top: margin_units(chrome.gutter_y),
                bottom: 0,
            },
        }
    }
}

/// Поверхность панели: её внешний прямоугольник без внешних отступов рамки.
///
/// Внешний прямоугольник egui включает отступы-зазоры, а цвет панели и скруглённые углы
/// относятся только к поверхности внутри них.
pub fn surface_rect(outer: Rect, margin: Margin) -> Rect {
    Rect::from_min_max(
        outer.min + egui::vec2(f32::from(margin.left), f32::from(margin.top)),
        outer.max - egui::vec2(f32::from(margin.right), f32::from(margin.bottom)),
    )
}

/// Закрашиваем всё окно цветом фона: зазоры и отступы между панелями прозрачны для рамок,
/// и без подложки в них просвечивал бы цвет очистки кадра.
pub fn paint_window_background(ui: &Ui, background: Color32) {
    ui.painter().rect_filled(ui.max_rect(), 0.0, background);
}

/// Скругляем углы готовых поверхностей панелей.
///
/// Вызывать после того, как панели нарисованы: маска закрашивает только уголки между
/// квадратным углом и дугой, поэтому содержимое панелей о скруглении ничего не знает.
pub fn paint_surface_corners(
    ui: &Ui,
    chrome: &PanelChrome,
    background: Color32,
    edge: Color32,
    surfaces: impl IntoIterator<Item = Rect>,
) {
    for surface in surfaces {
        paint_corner_masks(ui.painter(), surface, chrome.corner_radius, background);
        // Тонкая линия поверх среза: без неё угол выглядит вырезанным, а не скруглённым.
        ui.painter().rect_stroke(
            surface,
            chrome.corner_radius,
            Stroke::new(1.0, edge),
            StrokeKind::Inside,
        );
    }
}

/// Переводим токен в целые единицы `Margin`: egui хранит отступы целыми. Отрицательные и слишком большие значения не имеют смысла для отступа.
fn margin_units(points: f32) -> i8 {
    points.round().clamp(0.0, f32::from(i8::MAX)) as i8
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    /// Отступы равны токенам оправы, лишних нет.
    #[test]
    fn margins_follow_the_chrome_tokens() {
        let margins = PanelMargins::from_chrome(&PanelChrome::default());
        // Библиотека: отступ окна слева, зазор до превью справа.
        assert_eq!((margins.library.left, margins.library.right), (9, 7));
        // Инспектор: зазор до превью слева, отступ окна справа.
        assert_eq!((margins.inspector.left, margins.inspector.right), (7, 9));
        // Таймлайн: отступы по бокам, зазор до верхней зоны сверху, снизу ничего.
        assert_eq!(
            (
                margins.timeline.left,
                margins.timeline.top,
                margins.timeline.bottom
            ),
            (9, 6, 0)
        );
        // Вертикальных отступов у боковых панелей нет: зазор принадлежит таймлайну.
        assert_eq!((margins.library.top, margins.library.bottom), (0, 0));
        assert_eq!((margins.inspector.top, margins.inspector.bottom), (0, 0));
    }

    /// Превью отступает от края окна только там, где соседняя панель скрыта.
    #[test]
    fn preview_takes_over_the_inset_of_a_hidden_neighbor() {
        let margins = PanelMargins::from_chrome(&PanelChrome::default());
        let sides = |margin: Margin| (margin.left, margin.right);
        assert_eq!(sides(margins.center(|_| true)), (0, 0));
        assert_eq!(
            sides(margins.center(|panel| panel != PanelId::Library)),
            (9, 0)
        );
        assert_eq!(sides(margins.center(|_| false)), (9, 9));
    }

    /// Поверхность — внешний прямоугольник без отступов, по-прежнему внутри него.
    #[test]
    fn surface_excludes_outer_margins() {
        let outer = Rect::from_min_size(pos2(0.0, 36.0), vec2(414.0, 396.0));
        let margins = PanelMargins::from_chrome(&PanelChrome::default());
        let surface = surface_rect(outer, margins.library);
        // Повторяет измеренную поверхность библиотеки: x 9..407 при окне 1360.
        assert_eq!((surface.left(), surface.right()), (9.0, 407.0));
        assert_eq!((surface.top(), surface.bottom()), (36.0, 432.0));
    }

    /// Токен вне диапазона `i8` не ломает отступ: значение ограничивается, а не переполняется.
    #[test]
    fn margin_units_are_clamped_not_wrapped() {
        assert_eq!(margin_units(-5.0), 0);
        assert_eq!(margin_units(6.4), 6);
        assert_eq!(margin_units(6.5), 7);
        assert_eq!(margin_units(10_000.0), i8::MAX);
    }
}
