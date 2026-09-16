//! Модальная справка реально подключённых горячих клавиш.

use eframe::egui::{Color32, Frame, Id, Modal, RichText, Ui};

use crate::app::editor_actions::SHORTCUTS;
use crate::config::AppConfig;

/// Рисует доступную таблицу сочетаний и возвращает, нужно ли закрыть modal.
pub fn show(ui: &mut Ui, config: &AppConfig) -> bool {
    let modal = Modal::new(Id::new("editor_shortcuts"))
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(Frame::popup(ui.style()))
        .show(ui.ctx(), |dialog| {
            dialog.set_min_width(410.0);
            dialog.label(RichText::new("Keyboard shortcuts").size(17.0));
            dialog.add_space(8.0);
            for shortcut in SHORTCUTS {
                dialog.horizontal(|row| {
                    row.colored_label(config.theme.text_primary, shortcut.label);
                    row.with_layout(
                        eframe::egui::Layout::right_to_left(eframe::egui::Align::Center),
                        |right| {
                            right.colored_label(config.theme.accent, shortcut.keys);
                        },
                    );
                });
            }
            dialog.add_space(6.0);
            dialog.colored_label(
                config.theme.text_secondary,
                "Text fields and modal dialogs keep these keys for themselves.",
            );
        });
    modal.should_close()
}
