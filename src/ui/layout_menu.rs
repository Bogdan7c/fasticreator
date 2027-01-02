//! Меню Layout в шапке окна: видимость панелей, масштаб интерфейса и возврат компоновки.
//!
//! Меню ничего не меняет само: оно показывает текущие настройки рабочего пространства
//! и возвращает выбранное действие. Исполняет действие владелец настроек, а запись на диск
//! идёт тем же путём, что и перетаскивание кромки панели.
//!
//! Меню — единственный способ вернуть компоновку, если панель скрыта или утянута: поэтому
//! его кнопка закреплена в шапке и не уезжает при прокрутке.

// Импортируем всплывающую панель egui: она открывается по нажатию кнопки и закрывается сама.
use crate::widgets::deed::LeadsTo as _;
use egui::{Popup, PopupCloseBehavior, Ui};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
use crate::theme::ThemeChoice;
// Импортируем настройки рабочего пространства: меню показывает их текущие значения.
use crate::workspace::{PanelId, UiScale, WindowMemory, WorkspaceAction, WorkspaceSettings};
// Импортируем кнопку шапки и признак её вида.
use crate::widgets::chrome::icon_button;
// Импортируем общее оформление меню.
use crate::widgets::menu::{
    menu_header, menu_marked_row, menu_row, menu_separator, menu_switch_row,
};
// Импортируем значок кнопки меню и вид выбранного контрола.
use crate::widgets::control::Selection;
use crate::widgets::icons::IconKind;

// Размер кнопки меню в шапке: он же был у прежней кнопки.
const BUTTON_SIZE: f32 = crate::theme::shape::BUTTON_HEIGHT;

// Рисуем кнопку Layout и её меню. Возвращаем выбранное действие, если пользователь его выбрал.
pub fn show(
    // Место в шапке, где стоит кнопка меню.
    ui: &mut Ui,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Текущие настройки: тема и масштаб.
    settings: &WorkspaceSettings,
    // Каким оставили окно: видимость панелей.
    memory: &WindowMemory,
) -> Option<WorkspaceAction> {
    // Кнопка меню в шапке: вид прежний, добавилось только меню.
    let response = icon_button(
        // Место кнопки в шапке.
        ui,
        // Размер кнопки.
        BUTTON_SIZE,
        // Значок компоновки.
        IconKind::Layout,
        // Цвет значка.
        config.theme.text_primary,
        // Кнопка выглядит действующей: она открывает меню компоновки.
        Selection::Normal,
        // Подпись кнопки: она же доступное имя.
        "Layout",
        // Конфиг темы.
        config,
    );
    // Выбранное действие забирает вызывающий код.
    let mut action: Option<WorkspaceAction> = None;
    // Переключатели меню не закрывают: панели часто включают и выключают по нескольку.
    let menu = Popup::menu(&response).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    menu.show(|ui| {
        // Пункты идут одним столбцом шириной с меню.
        ui.set_min_width(crate::widgets::menu::MENU_WIDTH);
        // Расстояние между строками небольшое: меню выглядит плотным.
        ui.spacing_mut().item_spacing.y = 2.0;
        // Видимость каждой панели: переключатель показывает текущее состояние.
        for panel in PanelId::ALL {
            // Нажатие по строке переключает панель.
            if menu_switch_row(ui, panel.label(), memory.panel_visible(panel), config).clicked() {
                // Запоминаем выбранное действие.
                action = Some(WorkspaceAction::TogglePanel(panel));
            }
        }
        menu_separator(ui, config);
        menu_header(ui, "Theme", config);
        for theme in ThemeChoice::ALL {
            // Меню остаётся открытым: обе темы сравнивают, щёлкая туда и обратно.
            if menu_marked_row(ui, theme.label(), settings.theme == theme, config)
                .leads_to(&["settings.set"])
                .about(["interface.theme"])
                .clicked()
            {
                action = Some(WorkspaceAction::SetTheme(theme));
            }
        }
        menu_separator(ui, config);
        // Заголовок группы масштаба: он поясняет, что меняют следующие строки.
        menu_header(ui, "UI scale", config);
        // Варианты масштаба: действующий отмечен галочкой.
        for scale in UiScale::ALL {
            // Нажатие по строке выбирает масштаб.
            if menu_marked_row(ui, scale.label(), settings.scale == scale, config)
                .leads_to(&["settings.set"])
                .about(["interface.scale"])
                .clicked()
            {
                // Запоминаем выбранное действие.
                action = Some(WorkspaceAction::SetScale(scale));
                // Масштаб сдвигает всю шапку: открытое меню оказалось бы не у своей кнопки.
                ui.close();
            }
        }
        // Отделяем настройки от возврата компоновки.
        menu_separator(ui, config);
        // Возврат стартовой компоновки: размеры, видимость и масштаб.
        if menu_row(ui, "Reset layout", config)
            .leads_to(&["settings.set"])
            .about(["interface.scale"])
            .clicked()
        {
            // Запоминаем выбранное действие.
            action = Some(WorkspaceAction::ResetLayout);
            ui.close();
        }
    });
    // Отдаём выбор наружу.
    action
}

// Тесты меню компоновки: без нажатия оно ничего не меняет.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без настоящего окна.
    use egui::Context;

    // Проверяем, что меню рисуется и не выбирает действие без нажатия.
    #[test]
    fn menu_draws_without_action() {
        // Создаём контекст без окна.
        let context = Context::default();
        // Считаем выбранные действия за кадр.
        let mut actions: Vec<Option<WorkspaceAction>> = Vec::new();
        // Рисуем кадр с кнопкой меню в обычном ряду.
        let mut output = context.run_ui(Default::default(), |ui| {
            // Меню рисуется внутри горизонтального ряда, как в шапке.
            ui.horizontal(|row| {
                // Запоминаем выбор: без нажатия его не должно быть.
                actions.push(show(
                    row,
                    &AppConfig::default(),
                    &WorkspaceSettings::default(),
                    &WindowMemory::default(),
                ));
            });
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Меню открывается только по нажатию: без ввода действий нет.
        assert_eq!(actions, vec![None]);
    }
}
