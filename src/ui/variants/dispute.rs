//! Карточка спора: как было, пока ветки не разошлись, и что стоит у каждой стороны.
use super::{VariantWish, menu::shortened};
use crate::{
    config::AppConfig,
    state::variants::{DisputedChange, Taking, Verdict},
    theme::{fonts, shape::CONTROL_RADIUS},
    widgets::{
        button::{ButtonLook, labelled_button},
        control::{Availability, Selection},
    },
};
use egui::{Frame, Label, RichText, Sense, Stroke, Ui, Vec2};

const PADDING: i8 = 12;
const TEXT: f32 = 12.5;
/// Поля кнопки по бокам от подписи.
const BUTTON_INSETS: f32 = 26.0;

pub(super) fn show(
    ui: &mut Ui,
    config: &AppConfig,
    taking: &mut Taking,
    dispute: &DisputedChange,
    wishes: &mut Vec<VariantWish>,
) {
    let theme = &config.theme;
    let card = Frame::new()
        .stroke(Stroke::new(1.0, theme.conflict))
        .corner_radius(CONTROL_RADIUS)
        .inner_margin(PADDING);
    card.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|line| {
            line.spacing_mut().item_spacing.x = 5.0;
            let title = fonts::strong(&dispute.title, TEXT, theme.text_primary);
            // Щелчок по имени ведёт к месту, как и в строках списка.
            let title = Label::new(title).truncate().selectable(false);
            if line.add(title.sense(Sense::click())).clicked() {
                wishes.extend(dispute.spot.map(VariantWish::GoTo));
            }
            let words = RichText::new("changed in both").size(TEXT);
            line.label(words.color(theme.conflict));
        });
        ui.add_space(4.0);
        let was = RichText::new(&dispute.was).size(TEXT);
        ui.add(Label::new(was.color(theme.text_secondary)).wrap());
        ui.add_space(10.0);
        ui.horizontal_wrapped(|line| {
            line.spacing_mut().item_spacing = Vec2::new(10.0, 6.0);
            for (verdict, deed, value) in [
                (Verdict::Mine, "Keep mine", &dispute.mine),
                (Verdict::Theirs, "Take theirs", &dispute.theirs),
            ] {
                let chosen = Selection::of(taking.verdict(dispute) == Some(verdict));
                if side(line, config, (deed, value), chosen) {
                    taking.decide(dispute, verdict);
                }
            }
        });
    });
}

/// Кнопка одной стороны: выбранная контрастна. Отвечает, нажали ли её.
fn side(ui: &mut Ui, config: &AppConfig, (deed, value): (&str, &str), chosen: Selection) -> bool {
    let whole = if value.is_empty() {
        deed.to_owned()
    } else {
        format!("{deed} · {value}")
    };
    // Длинный текст титра в кнопку не лезет: целиком он в подсказке.
    let label = shortened(ui, &whole, ui.max_rect().width() - BUTTON_INSETS);
    let look = if chosen.is_selected() {
        ButtonLook::Contrast
    } else {
        ButtonLook::Raised
    };
    let button = labelled_button(ui, None, &label, look, Availability::enabled(), config);
    let is_clicked = button.clicked();
    if label != whole {
        button.on_hover_text(whole);
    }
    is_clicked
}
