//! Модальная справка реально подключённых горячих клавиш.

use egui::{Color32, Frame, Id, Modal, RichText, Ui};

use crate::config::AppConfig;
use crate::ui::editor_request::{SHORTCUTS, Shortcut, ShortcutGroup};

/// Длинный список прокручивается, чтобы окно помещалось на небольшом экране.
const MAX_LIST_HEIGHT: f32 = 440.0;

/// Рисует доступную таблицу сочетаний и возвращает, нужно ли закрыть modal.
pub fn show(ui: &mut Ui, config: &AppConfig) -> bool {
    let modal = Modal::new(Id::new("editor_shortcuts"))
        .backdrop_color(Color32::from_black_alpha(140))
        .frame(Frame::popup(ui.style()))
        .show(ui.ctx(), |dialog| {
            dialog.set_min_width(410.0);
            dialog.label(RichText::new("Keyboard shortcuts").size(17.0));
            dialog.add_space(8.0);
            egui::ScrollArea::vertical()
                .max_height(MAX_LIST_HEIGHT)
                .show(dialog, |list| {
                    for group in ShortcutGroup::ALL {
                        list.add_space(6.0);
                        list.strong(group.label());
                        for shortcut in SHORTCUTS.iter().filter(|item| item.group == group) {
                            show_row(list, config, shortcut);
                        }
                    }
                });
            dialog.add_space(6.0);
            dialog.colored_label(
                config.theme.text_secondary,
                "Text fields and modal dialogs keep these keys for themselves.",
            );
        });
    modal.should_close()
}

fn show_row(ui: &mut Ui, config: &AppConfig, shortcut: &Shortcut) {
    ui.horizontal(|row| {
        row.colored_label(config.theme.text_secondary, shortcut.label);
        row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |right| {
            right.add_space(12.0);
            right.colored_label(config.theme.accent, shortcut.hint());
        });
    });
}
