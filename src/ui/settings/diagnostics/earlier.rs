//! Моменты, которые человек сберёг в прошлые запуски редактора. Их записи лежат на диске и места не уступают, поэтому видеть их и уметь
//! отпустить нужно и сейчас, хотя в памяти от них уже ничего нет.
use super::{CARD_PADDING, DiagnosticsAction, DiagnosticsView, words};
use crate::{
    config::AppConfig,
    theme::shape::CONTROL_RADIUS,
    ui::anchor::note_heading,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Align, Layout, Ui};
use std::time::SystemTime;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    view: &DiagnosticsView,
    asked: &mut Vec<DiagnosticsAction>,
) {
    let theme = &config.theme;
    let status = view.status.iter();
    let kept = status.flat_map(|status| &status.disk.kept_before);
    for own in kept {
        note_heading(ui.ctx(), &own.name, ui.cursor().top());
        let frame = egui::Frame::new()
            .fill(theme.card_bg)
            .stroke(egui::Stroke::new(1.0, theme.panel_edge))
            .corner_radius(CONTROL_RADIUS)
            .inner_margin(CARD_PADDING);
        // Кнопки одинаковы у всех строк: без имени строки egui спутал бы их.
        ui.push_id(&own.name, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |end| {
                    let ready = Availability::enabled();
                    let look = ButtonLook::Raised;
                    if labelled_button(end, None, "Forget", look, ready, config).clicked() {
                        asked.push(DiagnosticsAction::ForgetEarlier(own.name.clone()));
                    }
                    end.with_layout(Layout::top_down(Align::Min), |text| {
                        text.colored_label(theme.text_primary, words::EARLIER);
                        text.colored_label(
                            theme.text_secondary,
                            words::earlier(own, SystemTime::now()),
                        );
                    });
                });
            });
        });
        ui.add_space(4.0);
    }
}
