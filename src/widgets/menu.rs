//! Общее оформление всплывающих меню: рамка, строка пункта, разделитель, строка с переключателем.
//!
//! Меню File и меню Layout обязаны выглядеть одинаково: это одно место оформления,
//! а не два похожих набора констант. Панели меню описывают только свои пункты.

// Импортируем геометрию всплывающей панели и рисование.
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, FontId, Pos2, Response, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType};

// Импортируем конфиг темы: цвета и размеры берутся оттуда.
use crate::config::AppConfig;
use crate::theme::shape::SMALL_RADIUS;
// Импортируем переключатель в стиле проекта: он же стоит в строке автоматического сохранения.
use crate::widgets::chrome::{SWITCH_SIZE, paint_switch};
// Импортируем признак включённого переключателя.
use crate::widgets::control::{Availability, ControlState, Selection};

// Ширина меню: подписи пунктов должны читаться целиком.
pub const MENU_WIDTH: f32 = 212.0;
// Высота строки меню.
pub const ROW_HEIGHT: f32 = 26.0;
/// Высота варианта с пояснением.
const CHOICE_HEIGHT: f32 = 40.0;
// Отступ текста внутри строки.
const ROW_TEXT_INSET: f32 = 8.0;
// Скругление рамки меню и подсветки строки.
// Высота разделителя между группами пунктов.
const SEPARATOR_HEIGHT: f32 = 7.0;
// Полуразмер отметки выбранного пункта.
const CHECK_RADIUS: f32 = 5.0;
// Толщина отметки выбранного пункта.
const CHECK_STROKE: f32 = 1.6;

/// Строка занимает всю ширину, которую меню объявило до неё: список под полем бывает шире обычного.
fn row_width(ui: &Ui) -> f32 {
    ui.min_rect().width().max(MENU_WIDTH)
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
    // В проверках подпись можно подменить.
    #[cfg(test)]
    let label: &str = &crate::widgets::words::said(label);
    // Строка занимает всю ширину меню.
    let size = Vec2::new(row_width(ui), ROW_HEIGHT);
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
    // В меню попадают и имена клипов любой длины: лишнее закрывает многоточие, а не край окна.
    let ink = config.theme.text_primary;
    let mut line = LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(12.5), ink);
    // Справа остаётся место для отметки выбранного пункта.
    let taken = 3.0 * ROW_TEXT_INSET + 2.0 * CHECK_RADIUS;
    line.wrap = TextWrapping::truncate_at_width(rect.width() - taken);
    let line = ui.painter().layout_job(line);
    let corner = rect.left_center() + Vec2::new(ROW_TEXT_INSET, -line.size().y / 2.0);
    let is_cut = line.elided;
    ui.painter().galley(corner, line, ink);
    let response = if is_cut {
        response.on_hover_text(label)
    } else {
        response
    };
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
        paint_check(ui, response.rect, config);
    }
    // Отдаём отклик строки.
    response
}

/// Галочка у правого края строки.
pub(crate) fn paint_check(ui: &Ui, row: egui::Rect, config: &AppConfig) {
    let center = Pos2::new(row.right() - ROW_TEXT_INSET - CHECK_RADIUS, row.center().y);
    let stroke = Stroke::new(CHECK_STROKE, config.theme.text_primary);
    let bottom = center + Vec2::new(-CHECK_RADIUS * 0.2, CHECK_RADIUS * 0.7);
    let start = center + Vec2::new(-CHECK_RADIUS, 0.0);
    let end = center + Vec2::new(CHECK_RADIUS, -CHECK_RADIUS * 0.7);
    ui.painter().line_segment([start, bottom], stroke);
    ui.painter().line_segment([bottom, end], stroke);
}

/// Вариант выбора с пояснением под названием. Меню заранее объявляет ширину, в которую
/// пояснение помещается.
pub fn menu_choice_row(
    ui: &mut Ui,
    title: &str,
    detail: &str,
    marked: Selection,
    config: &AppConfig,
) -> Response {
    let theme = &config.theme;
    let size = Vec2::new(row_width(ui), CHOICE_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, SMALL_RADIUS, theme.surface_hover);
    }
    let left = rect.left() + ROW_TEXT_INSET;
    for (y, text, size, ink) in [
        (rect.center().y - 1.0, title, 12.5, theme.text_primary),
        (rect.bottom() - 5.0, detail, 11.0, theme.text_secondary),
    ] {
        let font = FontId::proportional(size);
        let at = Pos2::new(left, y);
        ui.painter().text(at, Align2::LEFT_BOTTOM, text, font, ink);
    }
    if marked == Selection::Selected {
        paint_check(ui, rect, config);
    }
    let label = || WidgetInfo::labeled(WidgetType::Button, true, format!("{title}: {detail}"));
    response.widget_info(label);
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
    let (rect, _) = ui.allocate_exact_size(Vec2::new(row_width(ui), ROW_HEIGHT), Sense::hover());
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
    let (rect, _) =
        ui.allocate_exact_size(Vec2::new(row_width(ui), SEPARATOR_HEIGHT), Sense::hover());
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

    /// Имя клипа длиннее меню обрывается многоточием внутри строки.
    #[test]
    fn a_long_name_stays_inside_the_row() {
        let context = Context::default();
        let mut row = egui::Rect::NOTHING;
        let mut output = context.run_ui(Default::default(), |ui| {
            let name = "Fits Anastasia Konstantinopolskaya Vodkina and the others";
            row = menu_row(ui, name, &AppConfig::default()).rect;
        });
        let texts = output.shapes.iter().filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.visual_bounding_rect()),
            _ => None,
        });
        let texts: Vec<_> = texts.collect();
        output.textures_delta.clear();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].right() < row.right(), "{texts:?} в {row:?}");
    }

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
