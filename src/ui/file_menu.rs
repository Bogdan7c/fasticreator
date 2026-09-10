//! Меню File в шапке окна: New, Open, Save, Save As и автоматическое сохранение.
//!
//! Меню нарисовано в стиле проекта, а не стандартными кнопками egui: шапка сохраняет
//! прежний вид, а всплывающая панель появляется только по нажатию. Пункты меню ничего
//! не делают сами: панель возвращает выбранный пункт, а исполняет его приложение.
//! Клавиатурные сочетания этих действий появятся на шаге 19 и пойдут тем же маршрутом.

// Импортируем геометрию всплывающей панели и рисование.
use eframe::egui::{
    Align2, CornerRadius, FontId, Frame, Margin, Popup, Response, Sense, Stroke, Ui, Vec2,
};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
// Импортируем кнопку шапки: меню открывается ею же.
use crate::widgets::chrome::{outline_button, toggle_switch};
// Импортируем признак включённого переключателя.
use crate::widgets::control::Selection;
// Импортируем значок кнопки меню.
use crate::widgets::icons::IconKind;

// Пункт меню, который выбрал пользователь.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileMenuChoice {
    // Создать новый проект.
    New,
    // Открыть проект из файла.
    Open,
    // Сохранить проект по известному пути.
    Save,
    // Сохранить проект под выбранным именем.
    SaveAs,
    // Включить или выключить автоматическое сохранение.
    ToggleAutosave,
}

// Ширина меню: подписи пунктов должны читаться целиком.
const MENU_WIDTH: f32 = 196.0;
// Высота строки меню.
const ROW_HEIGHT: f32 = 24.0;
// Отступ текста внутри строки.
const ROW_TEXT_INSET: f32 = 8.0;
// Скругление рамки меню и подсветки строки.
const MENU_CORNER_RADIUS: u8 = 6;
// Высота разделителя между группами пунктов.
const SEPARATOR_HEIGHT: f32 = 7.0;

// Рисуем кнопку File и её меню. Возвращаем выбранный пункт, если пользователь его выбрал.
pub fn show(
    // Место в шапке, где стоит кнопка меню.
    ui: &mut Ui,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Включено ли автоматическое сохранение: переключатель показывает текущее состояние.
    autosave: bool,
) -> Option<FileMenuChoice> {
    // Кнопка меню в шапке: тот же стиль, что у остальных подписей шапки.
    let response = outline_button(ui, IconKind::Menu, "File", config);
    // Выбранный пункт забирает вызывающий код.
    let mut choice: Option<FileMenuChoice> = None;
    // Меню открывается нажатием и закрывается щелчком мимо или выбором пункта.
    Popup::menu(&response).show(|ui| {
        // Оформление меню задаём сами: фон, рамка и отступы приходят из темы проекта.
        menu_frame(config).show(ui, |ui| {
            // Пункты меню идут одним столбцом.
            ui.set_min_width(MENU_WIDTH);
            // Расстояние между строками небольшое: меню выглядит плотным.
            ui.spacing_mut().item_spacing.y = 2.0;
            // Создание нового проекта.
            if menu_row(ui, "New Project", config).clicked() {
                // Запоминаем выбранный пункт.
                choice = Some(FileMenuChoice::New);
            }
            // Открытие проекта из файла.
            if menu_row(ui, "Open Project…", config).clicked() {
                // Запоминаем выбранный пункт.
                choice = Some(FileMenuChoice::Open);
            }
            // Сохранение проекта по известному пути.
            if menu_row(ui, "Save", config).clicked() {
                // Запоминаем выбранный пункт.
                choice = Some(FileMenuChoice::Save);
            }
            // Сохранение под выбранным именем файла.
            if menu_row(ui, "Save As…", config).clicked() {
                // Запоминаем выбранный пункт.
                choice = Some(FileMenuChoice::SaveAs);
            }
            // Отделяем работу с файлом от автоматического сохранения.
            separator(ui, config);
            // Строка автоматического сохранения с переключателем.
            if autosave_row(ui, config, autosave).clicked() {
                // Запоминаем выбранный пункт.
                choice = Some(FileMenuChoice::ToggleAutosave);
            }
        });
    });
    // Отдаём выбор наружу.
    choice
}

// Собираем рамку меню в стиле окна.
fn menu_frame(config: &AppConfig) -> Frame {
    // Фон меню, рамка и небольшой внутренний отступ.
    Frame::new()
        // Фон всплывающей панели светлее фона панелей.
        .fill(config.theme.surface_raised)
        // Рамка отделяет меню от содержимого под ним.
        .stroke(Stroke::new(1.0, config.theme.border_control))
        // Скругление рамки меню.
        .corner_radius(CornerRadius::same(MENU_CORNER_RADIUS))
        // Внутренний отступ меню.
        .inner_margin(Margin::same(4))
}

// Рисуем пункт меню и сообщаем о нажатии.
fn menu_row(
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
        ui.painter().rect_filled(rect, 4.0, fill);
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
    // Отдаём отклик строки: по нему вызывающий код узнаёт о нажатии.
    response
}

// Рисуем разделитель между группами пунктов.
fn separator(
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

// Рисуем строку автоматического сохранения с переключателем.
fn autosave_row(
    // Место отрисовки меню.
    ui: &mut Ui,
    // Конфиг темы.
    config: &AppConfig,
    // Включено ли автоматическое сохранение.
    autosave: bool,
) -> Response {
    // Строка занимает всю ширину меню.
    let size = Vec2::new(MENU_WIDTH, ROW_HEIGHT);
    // Нажатие распознаётся по всей строке.
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Подсвечиваем строку под курсором.
    if response.hovered() {
        // Строка под курсором светлее фона меню.
        ui.painter()
            .rect_filled(rect, 4.0, config.theme.surface_hover);
    }
    // Подпись слева.
    ui.painter().text(
        // Точка начала текста внутри строки.
        rect.left_center() + Vec2::new(ROW_TEXT_INSET, 0.0),
        // Текст идёт влево от точки.
        Align2::LEFT_CENTER,
        // Подпись пункта.
        "Autosave",
        // Размер текста как у остальных пунктов.
        FontId::proportional(12.5),
        // Цвет основного текста.
        config.theme.text_primary,
    );
    // Переключатель ставим у правого края строки.
    let switch_size = Vec2::new(34.0, 18.0);
    // Прямоугольник переключателя внутри строки.
    let switch_rect = eframe::egui::Rect::from_min_size(
        // Правый край строки минус отступ и ширина переключателя.
        eframe::egui::pos2(
            rect.right() - ROW_TEXT_INSET - switch_size.x,
            rect.center().y - switch_size.y / 2.0,
        ),
        // Размер переключателя.
        switch_size,
    );
    // Отводим место под переключатель и рисуем его состояние.
    let mut switch_ui = ui.new_child(eframe::egui::UiBuilder::new().max_rect(switch_rect));
    // Переключатель ничего не запоминает: состояние приходит из приложения.
    // Подпись переключателя та же, что у строки: её читает и программа чтения с экрана.
    let _ = toggle_switch(&mut switch_ui, Selection::of(autosave), "Autosave", config);
    // Нажатие по всей строке переключает автоматическое сохранение.
    response
}

// Тесты меню: набор пунктов и их подписи остаются прежними.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем отклик строки меню: тест проверяет рисование без окна.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без настоящего окна.
    use eframe::egui::Context;

    // Проверяем, что меню рисуется и не выбирает пункт без нажатия.
    #[test]
    // Тест отрисовки меню.
    fn menu_draws_without_choice() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Считаем выбранные пункты за кадр.
        let mut choices: Vec<Option<FileMenuChoice>> = Vec::new();
        // Рисуем кадр с панелью, в которой стоит кнопка меню.
        let mut output = context.run_ui(Default::default(), |ui| {
            // Меню рисуется внутри обычного горизонтального ряда.
            ui.horizontal(|row| {
                // Запоминаем выбор: без нажатия его не должно быть.
                choices.push(show(row, &AppConfig::default(), false));
            });
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Меню открывается только по нажатию: без ввода выбора нет.
        assert_eq!(choices, vec![None]);
    }

    // Проверяем, что строка меню занимает всю ширину: геометрия не зависит от подписи.
    #[test]
    // Тест геометрии строки.
    fn menu_row_keeps_menu_width() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Запоминаем прямоугольник строки.
        let mut rects = Vec::new();
        // Рисуем одну строку меню.
        let mut output = context.run_ui(Default::default(), |ui| {
            // Строка рисуется напрямую: так проверяется её геометрия.
            let response = menu_row(ui, "Save", &AppConfig::default());
            // Запоминаем прямоугольник отклика.
            rects.push(response.rect);
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Ширина строки равна ширине меню.
        assert_eq!(rects[0].width(), MENU_WIDTH);
        // Высота строки равна высоте пункта.
        assert_eq!(rects[0].height(), ROW_HEIGHT);
    }
}
