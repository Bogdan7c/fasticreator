//! Верхняя шапка: меню File, состояние сохранения, имя проекта и кнопки окна.
//!
//! Шапка ничего не решает сама: она рисует состояние, которое посчитал владелец документа,
//! и возвращает действия приложению. Поэтому закрытие окна из шапки — это просьба,
//! а не команда: приложение сначала спросит про несохранённые правки.

// Импортируем путь файла проекта: подсказка показывает, где лежит проект.
use std::path::Path;
// Импортируем системное время: подсказка показывает, когда проект был записан.
use std::time::SystemTime;

use eframe::egui::{Align, Align2, FontId, Id, Layout, PointerButton, Sense, Ui, ViewportCommand};

use crate::config::AppConfig;
// Импортируем состояние сохранности: шапка показывает его словами из notices.
use crate::editor::SaveState;
use crate::state::UiState;
// Импортируем меню файла и надписи: тексты живут в notices, а меню — в своей панели.
use crate::ui::{file_menu, notices};
use crate::widgets::chrome::{export_button, icon_button, logo, outline_button};
use crate::widgets::control::Selection;
use crate::widgets::icons::IconKind;

// Всё, что шапка знает о файле проекта.
pub struct FileStatus<'a> {
    // Состояние сохранности документа: его считает владелец документа, а не часы кадра.
    pub save: SaveState,
    // Путь файла проекта, если он известен.
    pub location: Option<&'a Path>,
    // Время последней успешной записи, если оно известно.
    pub saved_at: Option<SystemTime>,
    // Включено ли автоматическое сохранение.
    pub autosave: bool,
}

// Что шапка просит у приложения.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopBarAction {
    // Выбранный пункт меню File.
    File(file_menu::FileMenuChoice),
    // Просьба закрыть окно: приложение сначала спросит про несохранённые правки.
    RequestClose,
}

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
    // Состояние файла проекта: подпись сохранения и содержимое меню.
    file: FileStatus<'_>,
) -> Vec<TopBarAction> {
    // Действия шапки за этот кадр.
    let mut actions = Vec::new();
    let full = ui.max_rect();
    ui.painter().text(
        full.center(),
        Align2::CENTER_CENTER,
        &state.project_name,
        FontId::proportional(13.0),
        config.theme.text_primary,
    );
    let titlebar_response = ui.interact(full, Id::new("window_titlebar"), Sense::click_and_drag());
    if titlebar_response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if titlebar_response.double_clicked() {
        let maximized = ui
            .input(|input| input.viewport().maximized)
            .unwrap_or(false);
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    ui.horizontal(|row| {
        row.set_min_height(full.height());
        row.spacing_mut().item_spacing.x = 8.0;
        row.add_space(8.0);
        logo(row, config);
        // Меню File: New, Open, Save, Save As и автоматическое сохранение.
        if let Some(choice) = file_menu::show(row, config, file.autosave) {
            // Пункт меню исполняет приложение: шапка только сообщает выбор.
            actions.push(TopBarAction::File(choice));
        }
        // Подпись говорит правду о проекте: файла ещё нет, есть правки или он записан.
        let label = row.colored_label(
            config.theme.text_secondary,
            notices::save_state_label(file.save),
        );
        // Пока подсказка открыта, время «сколько прошло» должно обновляться.
        if label.hovered() {
            // Считаем подсказку в этом кадре: время записи показывается как «сколько прошло».
            label.on_hover_text(notices::save_hint(file.location, file.saved_at));
            // Обновляем подпись раз в секунду: чаще незачем.
            row.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.spacing_mut().item_spacing.x = 4.0;
            right.add_space(8.0);
            if icon_button(
                right,
                22.0,
                IconKind::Close,
                config.theme.text_primary,
                Selection::Normal,
                "Close",
                config,
            )
            .clicked()
            {
                // Закрытие окна проходит через приложение: оно спросит про несохранённые правки.
                actions.push(TopBarAction::RequestClose);
            }
            if icon_button(
                right,
                22.0,
                IconKind::Maximize,
                config.theme.text_secondary,
                Selection::Normal,
                "Maximize",
                config,
            )
            .clicked()
            {
                let maximized = right
                    .input(|input| input.viewport().maximized)
                    .unwrap_or(false);
                right
                    .ctx()
                    .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            if icon_button(
                right,
                22.0,
                IconKind::Minimize,
                config.theme.text_secondary,
                Selection::Normal,
                "Minimize",
                config,
            )
            .clicked()
            {
                right
                    .ctx()
                    .send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            right.add_space(6.0);
            let _ = export_button(right, config);
            let _ = outline_button(right, IconKind::Share, "Share", config);
            let _ = outline_button(right, IconKind::Keyboard, "Shortcuts", config);
            let _ = icon_button(
                right,
                26.0,
                IconKind::Layout,
                config.theme.text_primary,
                Selection::Selected,
                "Layout",
                config,
            );
        });
    });
    // Отдаём действия приложению.
    actions
}
