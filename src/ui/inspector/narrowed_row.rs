//! Строка над списком эффектов: ручки сейчас одного клипа из выделенных, и как вернуться ко всем.
use super::{effect_list::EffectListRequest, rows::Edits};
use crate::{
    config::AppConfig,
    model::project::Clip,
    widgets::{
        button::{ButtonLook, labelled_button},
        control::Availability,
    },
};
use egui::{Label, RichText, Ui};

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    clip: &Clip,
    selected: usize,
    edits: &mut Edits,
) {
    ui.horizontal_wrapped(|line| {
        let told = format!("Only “{}”", clip.title());
        let told = RichText::new(told).color(config.theme.text_secondary);
        line.add(Label::new(told).truncate())
            .on_hover_text("The other selected clips have their own copies of the effect");
        let label = format!("All {selected} selected");
        let enabled = Availability::enabled();
        let back = labelled_button(line, None, &label, ButtonLook::Raised, enabled, config);
        if back.clicked() {
            edits.effect_list = Some(EffectListRequest::ShowAllSelected);
        }
    });
}
