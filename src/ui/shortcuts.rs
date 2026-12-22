//! Модальная справка реально подключённых горячих клавиш.

use egui::{Id, RichText, Ui};

use crate::config::AppConfig;
use crate::theme::fonts;
use crate::ui::editor_request::{SHORTCUTS, Shortcut, ShortcutGroup};
use crate::widgets::dialog::dialog;

/// Длинный список прокручивается, чтобы окно помещалось на небольшом экране.
const MAX_LIST_HEIGHT: f32 = 440.0;

/// Рисует доступную таблицу сочетаний и возвращает, нужно ли закрыть modal.
pub fn show(ui: &mut Ui, config: &AppConfig) -> bool {
    let modal = dialog(Id::new("editor_shortcuts"), config).show(ui.ctx(), |body| {
        body.set_min_width(410.0);
        body.label(fonts::strong(
            "Keyboard shortcuts",
            16.0,
            config.theme.text_primary,
        ));
        body.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(MAX_LIST_HEIGHT)
            .show(body, |list| {
                for group in ShortcutGroup::ALL {
                    list.add_space(6.0);
                    list.label(fonts::strong(
                        group.label(),
                        12.5,
                        config.theme.text_primary,
                    ));
                    for shortcut in SHORTCUTS.iter().filter(|item| item.group == group) {
                        show_row(list, config, shortcut);
                    }
                }
            });
        body.add_space(6.0);
        body.colored_label(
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
            right.label(
                RichText::new(shortcut.hint())
                    .font(fonts::digits(11.5))
                    .color(config.theme.text_primary),
            );
        });
    });
}
