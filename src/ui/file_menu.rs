//! Меню File в шапке окна: New, Open, Save, Save As и автоматическое сохранение.
//!
//! Меню нарисовано в стиле проекта, а не стандартными кнопками egui: шапка сохраняет
//! прежний вид, а всплывающая панель появляется только по нажатию. Пункты меню ничего
//! не делают сами: панель возвращает выбранный пункт, а исполняет его приложение.
//! Клавиатурные сочетания этих действий появятся на шаге 19 и пойдут тем же маршрутом.
//!
//! Оформление меню общее с меню Layout и живёт в [`crate::widgets::menu`]: здесь только
//! перечень пунктов и выбор пользователя.

// Импортируем всплывающую панель egui: она открывается по нажатию кнопки и закрывается сама.
use crate::widgets::deed::{self, LeadsTo as _};
use egui::containers::menu::SubMenu;
use egui::{Popup, PopupCloseBehavior, Ui};
use std::path::{Path, PathBuf};

// Импортируем конфиг темы и размеров.
use crate::config::AppConfig;
// Импортируем кнопку шапки: меню открывается ею же.
use crate::widgets::button::{ButtonLook, labelled_button};
use crate::widgets::control::Availability;
// Импортируем общее оформление меню: рамка, пункты, разделитель и строка с переключателем.
use crate::ui::editor_request::{EditorActionRequest, main_chord_of};
use crate::widgets::menu::{menu_hint_row, menu_separator, menu_switch_row};
// Импортируем значок кнопки меню.
use crate::widgets::icons::IconKind;

// Пункт меню, который выбрал пользователь.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileMenuChoice {
    // Создать новый проект.
    New,
    // Открыть проект из файла.
    Open,
    /// Открыть проект из списка недавних.
    OpenRecent(PathBuf),
    /// Забыть список недавних.
    ClearRecent,
    // Сохранить проект по известному пути.
    Save,
    // Сохранить проект под выбранным именем.
    SaveAs,
    /// Завести рабочую ветку: копию проекта, в которой пробуют.
    NewVariant,
    // Включить или выключить автоматическое сохранение.
    ToggleAutosave,
    /// Размер кадра, частота и звук этого проекта.
    OpenProjectSettings,
    /// Открыть настройки редактора.
    OpenSettings,
}

fn keys(action: EditorActionRequest) -> String {
    main_chord_of(action).unwrap_or_default()
}

// Рисуем кнопку File и её меню. Возвращаем выбранный пункт, если пользователь его выбрал.
pub fn show(
    // Место в шапке, где стоит кнопка меню.
    ui: &mut Ui,
    // Конфиг темы и размеров.
    config: &AppConfig,
    // Включено ли автоматическое сохранение: переключатель показывает текущее состояние.
    autosave: bool,
    // Недавние проекты, самый новый первым.
    recent: &[PathBuf],
    // Файл проекта, который уже открыт: предлагать его незачем.
    opened: Option<&Path>,
) -> Option<FileMenuChoice> {
    // Кнопка меню в шапке: тот же стиль, что у остальных подписей шапки.
    let response = labelled_button(
        ui,
        Some(IconKind::Menu),
        "File",
        ButtonLook::Raised,
        Availability::enabled(),
        config,
    );
    // Выбранный пункт забирает вызывающий код.
    let mut choice: Option<FileMenuChoice> = None;
    // Меню закрывает выбор пункта или щелчок мимо. Переключатель оставляет его открытым,
    // чтобы было видно новое положение.
    let menu = Popup::menu(&response).close_behavior(PopupCloseBehavior::CloseOnClickOutside);
    menu.show(|ui| {
        // Пункты меню идут одним столбцом.
        ui.set_min_width(crate::widgets::menu::MENU_WIDTH);
        // Расстояние между строками небольшое: меню выглядит плотным.
        ui.spacing_mut().item_spacing.y = 2.0;
        // Создание нового проекта.
        if menu_hint_row(
            ui,
            "New Project",
            &keys(EditorActionRequest::NewProject),
            config,
        )
        .leads_to(EditorActionRequest::NewProject.leads_to())
        .clicked()
        {
            // Запоминаем выбранный пункт.
            choice = Some(FileMenuChoice::New);
        }
        // Открытие проекта из файла.
        if menu_hint_row(
            ui,
            "Open Project…",
            &keys(EditorActionRequest::OpenProject),
            config,
        )
        .leads_to(EditorActionRequest::OpenProject.leads_to())
        .clicked()
        {
            // Запоминаем выбранный пункт.
            choice = Some(FileMenuChoice::Open);
        }
        if let Some(picked) = recent_rows(ui, config, recent, opened) {
            choice = Some(picked);
        }
        // Сохранение проекта по известному пути.
        if menu_hint_row(ui, "Save", &keys(EditorActionRequest::SaveProject), config)
            .leads_to(EditorActionRequest::SaveProject.leads_to())
            .clicked()
        {
            // Запоминаем выбранный пункт.
            choice = Some(FileMenuChoice::Save);
        }
        // Сохранение под выбранным именем файла.
        if menu_hint_row(
            ui,
            "Save As…",
            &keys(EditorActionRequest::SaveProjectAs),
            config,
        )
        .leads_to(EditorActionRequest::SaveProjectAs.leads_to())
        .clicked()
        {
            // Запоминаем выбранный пункт.
            choice = Some(FileMenuChoice::SaveAs);
        }
        if menu_hint_row(ui, "New Variant…", "", config)
            .leads_to(&["variant.make"])
            .clicked()
        {
            choice = Some(FileMenuChoice::NewVariant);
        }
        // Отделяем работу с файлом от автоматического сохранения.
        menu_separator(ui, config);
        // Строка автоматического сохранения с переключателем.
        if menu_switch_row(ui, "Autosave", autosave, config)
            .leads_to(deed::OWNER_ONLY)
            .clicked()
        {
            // Запоминаем выбранный пункт.
            choice = Some(FileMenuChoice::ToggleAutosave);
        }
        if menu_hint_row(ui, "Project Settings…", "", config)
            .leads_to(&["project.set"])
            .clicked()
        {
            choice = Some(FileMenuChoice::OpenProjectSettings);
        }
        if menu_hint_row(
            ui,
            "Settings…",
            &keys(EditorActionRequest::OpenSettings),
            config,
        )
        .clicked()
        {
            choice = Some(FileMenuChoice::OpenSettings);
        }
        if choice
            .as_ref()
            .is_some_and(|choice| *choice != FileMenuChoice::ToggleAutosave)
        {
            ui.close();
        }
    });
    // Отдаём выбор наружу.
    choice
}

/// Подменю `Open recent`. Пропавшие файлы и открытый проект не показываются; когда показать нечего, строки нет.
/// Диск спрашивают только пока открыто само меню File.
fn recent_rows(
    ui: &mut Ui,
    config: &AppConfig,
    recent: &[PathBuf],
    opened: Option<&Path>,
) -> Option<FileMenuChoice> {
    let others = recent.iter().filter(|path| Some(path.as_path()) != opened);
    let present: Vec<&PathBuf> = others.filter(|path| path.is_file()).collect();
    if present.is_empty() {
        return None;
    }
    let row = menu_hint_row(ui, "Open recent", "\u{203a}", config);
    let shown = SubMenu::new().show(ui, &row, |list| {
        list.set_min_width(crate::widgets::menu::MENU_WIDTH);
        let mut choice = None;
        for path in present {
            let name = path.file_stem().unwrap_or(path.as_os_str());
            let row = menu_hint_row(list, &name.to_string_lossy(), "", config);
            // Одинаковые имена различают по папке.
            let row = row.leads_to(&["project.open"]);
            if row.on_hover_text(path.display().to_string()).clicked() {
                choice = Some(FileMenuChoice::OpenRecent(path.clone()));
            }
        }
        menu_separator(list, config);
        if menu_hint_row(list, "Clear list", "", config).clicked() {
            choice = Some(FileMenuChoice::ClearRecent);
        }
        choice
    });
    shown.and_then(|shown| shown.inner)
}

// Тесты меню: меню рисуется и не выбирает пункт без нажатия.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем контекст egui: кадр рисуется без настоящего окна.
    use egui::Context;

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
                choices.push(show(row, &AppConfig::default(), false, &[], None));
            });
        });
        // Освобождаем то, что собрал кадр: тест не проверяет текстуры.
        output.textures_delta.clear();
        // Меню открывается только по нажатию: без ввода выбора нет.
        assert_eq!(choices, vec![None]);
    }
}
