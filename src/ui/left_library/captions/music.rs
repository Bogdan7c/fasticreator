//! Тумблеры полос под текстом. Тумблер «музыка остаётся целой» один и тот же, что бы ни вырезали.
use crate::widgets::deed::LeadsTo as _;
use crate::{
    config::AppConfig,
    state::transcript::MusicOnMontage,
    ui::left_library::{LibraryAction, TranscriptAction},
    widgets::{
        chrome::{SWITCH_SIZE, toggle_switch_with},
        control::{Availability, Selection},
    },
};
use egui::{Align, FontId, Layout, Response, Sense, Ui, Vec2};

const LABEL_SIZE: f32 = 13.0;
/// Между тумблером и его подписью в куске, который переносится целиком.
const SWITCH_GAP: f32 = 8.0;
/// Запас на округление: без него подпись, помещающаяся впритык, переносила бы последнее слово.
const ROUNDING: f32 = 1.0;
const KEEP_LABEL: &str = "Keep music";
const KEEP_HINT: &str = "Music plays on uncut. Turn off to cut it together with the words.";

/// Строка полосы: слева то, что рисует `lead`, у правого края — «Keep music». Не помещаются рядом — тумблер уходит на
/// свою строку. Без музыки на монтаже его нет.
pub(super) fn line_with_keep(
    ui: &mut Ui,
    row_height: f32,
    music: MusicOnMontage,
    config: &AppConfig,
    actions: &mut Vec<LibraryAction>,
    lead: impl FnOnce(&mut Ui),
) {
    let MusicOnMontage::Present { is_kept } = music else {
        line(ui, row_height, lead);
        return;
    };
    let needed = switch_width(ui, KEEP_LABEL, config);
    let position = Selection::of(is_kept);
    let mut is_toggled = false;
    let fits = line(ui, row_height, |row| {
        lead(row);
        let fits = row.available_width() >= needed;
        if fits {
            row.with_layout(Layout::right_to_left(Align::Center), |row| {
                let enabled = Availability::enabled();
                let switch = toggle_switch_with(row, position, KEEP_LABEL, enabled, config)
                    .leads_to(&["settings.set"]);
                switch_label(row, KEEP_LABEL, config).on_hover_text(KEEP_HINT);
                is_toggled = switch.on_hover_text(KEEP_HINT).clicked();
            });
        }
        fits
    });
    if !fits {
        line(ui, row_height, |row| {
            is_toggled = labelled_switch(row, position, KEEP_LABEL, KEEP_HINT, config);
        });
    }
    if is_toggled {
        let toggle = TranscriptAction::ToggleKeepMusic;
        actions.push(LibraryAction::Transcript(toggle));
    }
}

/// Строка полосы: содержимое стоит по середине её высоты.
fn line<R>(ui: &mut Ui, height: f32, content: impl FnOnce(&mut Ui) -> R) -> R {
    let row = ui.horizontal(|row| {
        row.set_min_height(height);
        content(row)
    });
    row.inner
}

/// Тумблер с подписью одним куском: в переносящейся строке они не расходятся. Подпись длиннее всей строки переносится по
/// словам, а не режется. Отвечает, нажали ли тумблер. Все они — правила разбора речи, то есть настройки программы.
pub(super) fn labelled_switch(
    row: &mut Ui,
    position: Selection,
    text: &str,
    hint: &str,
    config: &AppConfig,
) -> bool {
    let width = switch_width(row, text, config).min(row.max_rect().width());
    let size = Vec2::new(width, SWITCH_SIZE.y);
    let unit = row.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |unit| {
        unit.spacing_mut().item_spacing.x = SWITCH_GAP;
        let enabled = Availability::enabled();
        let switch =
            toggle_switch_with(unit, position, text, enabled, config).leads_to(&["settings.set"]);
        switch_label(unit, text, config).on_hover_text(hint);
        switch.on_hover_text(hint).clicked()
    });
    unit.inner
}

/// Сколько занимает тумблер с подписью в одну строку.
fn switch_width(ui: &Ui, text: &str, config: &AppConfig) -> f32 {
    let (color, font) = (config.theme.text_primary, FontId::proportional(LABEL_SIZE));
    let text = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    (SWITCH_SIZE.x + SWITCH_GAP + text.size().x + ROUNDING).ceil()
}

/// Подпись тумблера. Доступное имя уже носит он сам: подпись только нарисована.
fn switch_label(row: &mut Ui, text: &str, config: &AppConfig) -> Response {
    let (color, font) = (config.theme.text_primary, FontId::proportional(LABEL_SIZE));
    let room = row.available_width();
    let text = row.painter().layout(text.to_owned(), font, color, room);
    let (place, label) = row.allocate_exact_size(text.size(), Sense::hover());
    row.painter().galley(place.min, text, color);
    label
}
