//! Тумблер «музыка остаётся целой»: он один и тот же, что бы ни вырезали.
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    state::transcript::MusicOnMontage,
    ui::left_library::{LibraryAction, TranscriptAction},
    widgets::{
        chrome::toggle_switch_with,
        control::{Availability, Selection},
    },
};
use egui::{Align, FontId, Layout, Response, Sense, Ui};

const LABEL_SIZE: f32 = 13.0;

/// Прижат к правому краю строки. Без музыки на монтаже его нет.
pub(super) fn keep_switch(
    row: &mut Ui,
    music: MusicOnMontage,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
) {
    let MusicOnMontage::Present { is_kept } = music else {
        return;
    };
    row.with_layout(Layout::right_to_left(Align::Center), |row| {
        let enabled = Availability::enabled();
        let position = Selection::of(is_kept);
        let switch = toggle_switch_with(row, position, "Keep music", enabled, config);
        let label = switch_label(row, "Keep music", config);
        let hint = "Music plays on uncut. Turn off to cut it together with the words.";
        let switch = switch.leads_to(&["settings.set"]);
        if switch.on_hover_text(hint).clicked() {
            let toggle = TranscriptAction::ToggleKeepMusic;
            actions.push(LibraryAction::Transcript(toggle));
        }
        label.on_hover_text(hint);
    });
}

/// Подпись тумблера. Доступное имя уже носит он сам: подпись только нарисована.
pub(super) fn switch_label(row: &mut Ui, text: &str, config: &AppConfig) -> Response {
    let (color, font) = (config.theme.text_primary, FontId::proportional(LABEL_SIZE));
    let text = row.painter().layout_no_wrap(text.to_owned(), font, color);
    let (place, label) = row.allocate_exact_size(text.size(), Sense::hover());
    row.painter().galley(place.min, text, color);
    label
}
