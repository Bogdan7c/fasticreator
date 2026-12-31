//! Как считать для чужих программ: настройки спрашивают в миг просьбы, и дорога у окна и у службы одна.
use super::SettingsHome;
use crate::{
    engine::ports::{AsAsked, Asked, Card},
    session::works::Choices,
};
use std::{path::PathBuf, sync::Arc};

/// Мастерская на этой видеокарте, которая считает так, как человек просит прямо сейчас. Сменить настройку мог и сам заказчик,
/// мгновением раньше: ждать, пока о ней вспомнит окно, ему незачем. `project` — файл открытого проекта: рядом с ним лежит закреплённая физика.
pub fn as_asked<Shop: Card>(
    settings: &SettingsHome,
    shop: Arc<Shop>,
    project: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
) -> AsAsked<Shop> {
    let settings = settings.clone();
    AsAsked::new(shop, move |trials| {
        let now = settings.now();
        Asked {
            looks: now.footage_looks(),
            prepared: now.render_cache.style(trials),
            project: project(),
        }
    })
}

/// Настройки глазами служб, какими они стали к мигу вопроса.
pub fn chosen_in(settings: &SettingsHome) -> Choices {
    let settings = settings.clone();
    Choices::of(move || settings.now().of_works())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Настройку сменили на ходу — служба узнаёт об этом при следующем же вопросе.
    #[test]
    fn a_service_reads_what_is_chosen_now() {
        let home = SettingsHome::in_memory();
        let choices = chosen_in(&home);
        let before = home.now();
        assert_eq!(choices.now().calm, before.render_cache.start_after());
        home.change_as_owner(kernel::Cause::kernel(), &before, |settings| {
            settings.render_cache.start_after_seconds = 17;
        });
        assert_eq!(choices.now().calm, Duration::from_secs(17));
    }
}
