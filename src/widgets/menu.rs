//! Общее оформление всплывающих меню: рамка, строка пункта, разделитель, строка с переключателем.
//!
//! Меню File и меню Layout обязаны выглядеть одинаково: это одно место оформления,
//! а не два похожих набора констант. Панели меню описывают только свои пункты.

// Импортируем геометрию всплывающей панели и рисование.
use egui::{
    Align2, CornerRadius, FontId, Frame, Margin, Pos2, Response, Sense, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType,
};

// Импортируем конфиг темы: цвета и размеры берутся оттуда.
use crate::config::AppConfig;
use crate::theme::shape::{POPUP_RADIUS, SMALL_RADIUS};
// Импортируем переключатель в стиле проекта: он же стоит в строке автоматического сохранения.
use crate::widgets::chrome::{SWITCH_SIZE, paint_switch};
// Импортируем признак включённого переключателя.
use crate::widgets::control::{Availability, ControlState, Selection};

// Ширина меню: подписи пунктов должны читаться целиком.
pub const MENU_WIDTH: f32 = 212.0;
// Высота строки меню.
pub const ROW_HEIGHT: f32 = 26.0;
// Отступ текста внутри строки.
const ROW_TEXT_INSET: f32 = 8.0;
// Скругление рамки меню и подсветки строки.
// Высота разделителя между группами пунктов.
const SEPARATOR_HEIGHT: f32 = 7.0;
// Полуразмер отметки выбранного пункта.
const CHECK_RADIUS: f32 = 5.0;
// Толщина отметки выбранного пункта.
const CHECK_STROKE: f32 = 1.6;

// Собираем рамку меню в стиле окна.
pub fn menu_frame(config: &AppConfig) -> Frame {
    // Фон меню, рамка и небольшой внутренний отступ.
    Frame::new()
        // Фон всплывающей панели светлее фона панелей.
        .fill(config.theme.menu_bg)
        // Рамка отделяет меню от содержимого под ним.
        .stroke(Stroke::new(1.0, config.theme.border_control))
        // Скругление рамки меню.
        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
        // Внутренний отступ меню.
        .inner_margin(Margin::same(5))
        .shadow(egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: config.theme.popup_shadow,
        })
}

// Рисуем пункт меню и сообщаем о нажатии.
pub fn menu_row(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Подпись пункта.
    label: &str,
    // Конфиг темы.
    config: &AppConfig,
) -> Response {
    // Строка занимает всю ширину меню.
    let size = Vec2::new(MENU_WIDTH, ROW_HEIGHT);
    // Нажатие распознаётся по всей строке, а не только по тексту.
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Подсвечиваем строку под курсором и в момент нажатия.
    if response.hovered() {
        // Цвет подсветки зависит от нажатия: так строка выглядит живой.
        let fill = if response.is_pointer_button_down_on() {
            // Нажатая строка темнее.
            config.theme.surface_pressed
        } else {
            // Строка под курсором светлее фона меню.
            config.theme.surface_hover
        };
        // Заливаем строку со скруглением.
        ui.painter().rect_filled(rect, SMALL_RADIUS, fill);
    }
    // Подпись пункта с отступом от левого края.
    ui.painter().text(
        // Точка начала текста внутри строки.
        rect.left_center() + Vec2::new(ROW_TEXT_INSET, 0.0),
        // Текст идёт влево от точки.
        Align2::LEFT_CENTER,
        // Подпись пункта.
        label,
        // Размер текста как у подписей шапки.
        FontId::proportional(12.5),
        // Цвет основного текста.
        config.theme.text_primary,
    );
    // Имя пункта нужно программам чтения с экрана: сам текст нарисован поверх.
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    // Отдаём отклик строки: по нему вызывающий код узнаёт о нажатии.
    response
}

/// Пункт с подсказкой у правого края: туда меню пишет горячую клавишу.
pub fn menu_hint_row(ui: &mut Ui, label: &str, hint: &str, config: &AppConfig) -> Response {
    let response = menu_row(ui, label, config);
    ui.painter().text(
        response.rect.right_center() - Vec2::new(ROW_TEXT_INSET, 0.0),
        Align2::RIGHT_CENTER,
        hint,
        FontId::proportional(11.0),
        config.theme.text_secondary,
    );
    response
}

// Рисуем пункт меню с отметкой выбранного значения: так показывается действующий масштаб.
pub fn menu_marked_row(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Подпись пункта.
    label: &str,
    // Отмечен ли пункт как действующий.
    marked: bool,
    // Конфиг темы.
    config: &AppConfig,
) -> Response {
    // Строка рисуется тем же способом, что и обычный пункт.
    let response = menu_row(ui, label, config);
    // Отметку рисуем только у действующего пункта: остальные строки остаются как были.
    if marked {
        // Отметка стоит у правого края строки.
        let center = Pos2::new(
            // Правый край строки минус отступ и полуразмер отметки.
            response.rect.right() - ROW_TEXT_INSET - CHECK_RADIUS,
            // Отметка выровнена по центру строки.
            response.rect.center().y,
        );
        // Галочка рисуется двумя отрезками: короткий вниз и длинный вверх.
        let stroke = Stroke::new(CHECK_STROKE, config.theme.text_primary);
        // Живописец строки: отметка не выходит за её пределы.
        let painter = ui.painter();
        // Короткий отрезок галочки.
        painter.line_segment(
            [
                // Начало галочки.
                center + Vec2::new(-CHECK_RADIUS, 0.0),
                // Нижняя точка галочки.
                center + Vec2::new(-CHECK_RADIUS * 0.2, CHECK_RADIUS * 0.7),
            ],
            stroke,
        );
        // Длинный отрезок галочки.
        painter.line_segment(
            [
                // Нижняя точка галочки.
                center + Vec2::new(-CHECK_RADIUS * 0.2, CHECK_RADIUS * 0.7),
                // Конец галочки.
                center + Vec2::new(CHECK_RADIUS, -CHECK_RADIUS * 0.7),
            ],
            stroke,
        );
    }
    // Отдаём отклик строки.
    response
}

// Рисуем заголовок группы пунктов: он поясняет, что делают следующие строки.
// Заголовок не нажимается и не подсвечивается: это подпись, а не пункт.
pub fn menu_header(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Подпись заголовка.
    label: &str,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Заголовок занимает строку меню целиком.
    let (rect, _) = ui.allocate_exact_size(Vec2::new(MENU_WIDTH, ROW_HEIGHT), Sense::hover());
    // Подпись приглушена: она объясняет, но не спорит с пунктами.
    ui.painter().text(
        // Точка начала текста внутри строки.
        rect.left_center() + Vec2::new(ROW_TEXT_INSET, 0.0),
        // Текст идёт влево от точки.
        Align2::LEFT_CENTER,
        // Подпись группы.
        label,
        // Размер текста как у подписей шапки.
        FontId::proportional(11.0),
        // Приглушённый цвет вторичного текста.
        config.theme.text_secondary,
    );
}

// Рисуем разделитель между группами пунктов.
pub fn menu_separator(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Конфиг темы.
    config: &AppConfig,
) {
    // Разделитель занимает всю ширину меню.
    let (rect, _) = ui.allocate_exact_size(Vec2::new(MENU_WIDTH, SEPARATOR_HEIGHT), Sense::hover());
    // Линия идёт по середине отведённой высоты.
    ui.painter().hline(
        // Линия от левого края до правого.
        rect.x_range(),
        // Положение линии по вертикали.
        rect.center().y,
        // Тонкая линия цветом рамки контролов.
        Stroke::new(1.0, config.theme.border_control),
    );
}

// Рисуем строку меню с переключателем: подпись слева, состояние справа.
pub fn menu_switch_row(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Подпись строки.
    label: &str,
    // Включён ли переключатель.
    on: bool,
    // Конфиг темы.
    config: &AppConfig,
) -> Response {
    // Строка рисуется так же, как обычный пункт: нажатие распознаётся по всей ширине.
    let response = menu_row(ui, label, config);
    // Переключатель ставим у правого края строки.
    let switch_rect = egui::Rect::from_min_size(
        // Правый край строки минус отступ и ширина переключателя.
        Pos2::new(
            response.rect.right() - ROW_TEXT_INSET - SWITCH_SIZE.x,
            response.rect.center().y - SWITCH_SIZE.y / 2.0,
        ),
        // Размер переключателя.
        SWITCH_SIZE,
    );
    // Тумблер только нарисован: собственный контрол забирал бы щелчок у строки.
    let state = ControlState::of(&response, Selection::of(on), Availability::enabled());
    paint_switch(ui.painter(), switch_rect, state, config);
    // Программа чтения с экрана слышит в строке переключатель и его положение.
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    response
}

// Тесты оформления меню: строка держит ширину меню, отметка не выходит за её пределы.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без настоящего окна.
    use egui::Context;

    // Проверяем, что строка меню занимает всю ширину: геометрия не зависит от подписи.
    #[test]
    fn menu_row_keeps_menu_width() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Запоминаем прямоугольники строк.
        let mut rects = Vec::new();
        // Рисуем строки всех видов оформления меню.
        let mut output = context.run_ui(Default::default(), |ui| {
            // Обычный пункт.
            rects.push(menu_row(ui, "Save", &AppConfig::default()).rect);
            // Пункт с отметкой действующего значения.
            rects.push(menu_marked_row(ui, "125 %", true, &AppConfig::default()).rect);
            // Строка с переключателем.
            rects.push(menu_switch_row(ui, "Timeline", true, &AppConfig::default()).rect);
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Каждая строка шириной с меню и высотой с пункт.
        for rect in rects {
            // Сверяем ширину строки.
            assert_eq!(rect.width(), MENU_WIDTH);
            // Сверяем высоту строки.
            assert_eq!(rect.height(), ROW_HEIGHT);
        }
    }

    /// Щелчок прямо по тумблеру — тоже щелчок по строке.
    #[test]
    fn clicking_the_switch_itself_clicks_the_row() {
        let clicks = std::rc::Rc::new(std::cell::Cell::new(0));
        let counter = clicks.clone();
        let mut harness = egui_kittest::Harness::builder().build_ui(move |ui| {
            if menu_switch_row(ui, "Autosave", false, &AppConfig::default()).clicked() {
                counter.set(counter.get() + 1);
            }
        });
        harness.run();
        let row = egui_kittest::kittest::Queryable::get_by_label(&harness, "Autosave").rect();
        let switch = Pos2::new(row.right() - ROW_TEXT_INSET - 9.0, row.center().y);
        harness.hover_at(switch);
        harness.run();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos: switch,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
        }
        assert_eq!(clicks.get(), 1);
    }
}
