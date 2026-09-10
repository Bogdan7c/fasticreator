//! Верхняя шапка: автосохранение, имя проекта, Shortcuts/Share/Export и кнопки окна.

use eframe::egui::{
    Align, Align2, FontId, Id, Layout, PointerButton, Sense, Ui, ViewportCommand,
};

use crate::config::AppConfig;
use crate::state::ui_state::UiState;
use crate::widgets::chrome::{
    icon_button, outline_button, export_button, logo, current_clock,
};
use crate::widgets::icons::IconKind;

pub fn show(
    ui: &mut Ui,
    state: &mut UiState,
    config: &AppConfig,
) {
    let full = ui.max_rect();
    ui.painter().text(
        full.center(),
        Align2::CENTER_CENTER,
        &state.project_name,
        FontId::proportional(13.0),
        config.theme.text_primary,
    );
    let titlebar_response = ui.interact(
        full,
        Id::new("window_titlebar"),
        Sense::click_and_drag(),
    );
    if titlebar_response.drag_started_by(PointerButton::Primary) {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if titlebar_response.double_clicked() {
        let maximized = ui
            .input(|input| input.viewport().maximized)
            .unwrap_or(false);
        ui
            .ctx()
            .send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    }
    ui.horizontal(|row| {
        row.set_min_height(full.height());
        row.spacing_mut().item_spacing.x = 8.0;
        row.add_space(8.0);
        logo(row, config);
        row.colored_label(
            config.theme.text_secondary,
            format!("Auto saved: {}", current_clock()),
        );
        row.with_layout(Layout::right_to_left(Align::Center), |right| {
            right.spacing_mut().item_spacing.x = 4.0;
            right.add_space(8.0);
            if icon_button(
                right,
                22.0,
                IconKind::Close,
                config.theme.text_primary,
                None,
                "Close",
            )
            .clicked()
            {
                right.ctx().send_viewport_cmd(ViewportCommand::Close);
            }
            if icon_button(
                right,
                22.0,
                IconKind::Maximize,
                config.theme.text_secondary,
                None,
                "Maximize",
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
                None,
                "Minimize",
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
                Some(config.theme.card_bg),
                "Layout",
            );
        });
    });
}
