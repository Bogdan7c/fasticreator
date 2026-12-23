//! Окно с файлами эффекта: посмотреть, как он устроен, и забрать текст.
use crate::{
    config::AppConfig,
    state::effect_source::EffectSource,
    theme::fonts,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
        dialog::dialog,
    },
};
use egui::{Id, Response, ScrollArea, TextEdit, Ui, Vec2};

const SIZE: Vec2 = Vec2::new(720.0, 460.0);

fn button(ui: &mut Ui, label: &str, config: &AppConfig) -> Response {
    let look = ButtonLook::Raised;
    labelled_button(ui, None, label, look, Availability::enabled(), config)
}

/// Рисует окно и отвечает, пора ли его закрыть.
pub fn show(ui: &mut Ui, source: &mut EffectSource, config: &AppConfig) -> bool {
    let mut is_closed = false;
    let modal = dialog(Id::new("effect_source"), config).show(ui.ctx(), |body| {
        body.set_width(SIZE.x);
        let theme = &config.theme;
        body.label(fonts::strong(&source.title, 16.0, theme.text_primary));
        body.add_space(8.0);
        body.horizontal_wrapped(|row| {
            for (index, (name, _)) in source.files.iter().enumerate() {
                row.selectable_value(&mut source.shown, index, name);
            }
        });
        body.add_space(6.0);
        let text = source.shown_text();
        ScrollArea::both()
            // Другой файл открывается с начала.
            .id_salt(("effect_source", source.shown))
            .max_height(SIZE.y)
            .auto_shrink([false, false])
            .show(body, |list| {
                // Текст, который нельзя изменить, но можно выделить.
                let mut fixed = text;
                let field = TextEdit::multiline(&mut fixed)
                    .font(fonts::digits(12.0))
                    .desired_width(f32::INFINITY)
                    .frame(egui::Frame::NONE);
                list.add(field);
            });
        body.add_space(10.0);
        body.horizontal(|row| {
            if button(row, "Copy text", config).clicked() {
                row.ctx().copy_text(text.to_owned());
            }
            is_closed = button(row, "Close", config).clicked();
        });
    });
    is_closed || modal.should_close()
}
