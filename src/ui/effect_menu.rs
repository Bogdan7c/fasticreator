//! Меню эффекта: одно и то же на клипе и в библиотеке.
use crate::widgets::deed::LeadsTo as _;
use crate::{config::AppConfig, state::effect_note::EffectAction, widgets::menu::menu_row};
use egui::Ui;

/// Рисует пункты и отдаёт выбранный.
pub(crate) fn rows(
    menu: &mut Ui,
    offers: &[EffectAction],
    config: &AppConfig,
) -> Option<EffectAction> {
    let mut chosen = None;
    for offer in offers {
        if menu_row(menu, offer.label(), config)
            .leads_to(offer.leads_to())
            .clicked()
        {
            chosen = Some(*offer);
            menu.close();
        }
    }
    chosen
}
