//! Как считать для чужих программ: настройки спрашивают в миг просьбы, и дорога у окна и у службы одна.
use super::SettingsHome;
use crate::{
    engine::ports::{AsAsked, Asked, Card},
    session::works::{Choices, KnownModels},
};
use std::{path::PathBuf, sync::Arc};

/// Мастерская на этой видеокарте, которая считает так, как человек просит прямо сейчас. Сменить настройку мог и сам заказчик,
/// мгновением раньше: ждать, пока о ней вспомнит окно, ему незачем. `models` — каталог и скачанное, `project` — файл открытого проекта: рядом с ним лежит закреплённая физика.
pub fn as_asked<Shop: Card>(
    settings: &SettingsHome,
    models: &KnownModels,
    shop: Arc<Shop>,
    project: impl Fn() -> Option<PathBuf> + Send + Sync + 'static,
) -> AsAsked<Shop> {
    let (settings, models) = (settings.clone(), models.clone());
    AsAsked::new(shop, move |trials| {
        let now = settings.now();
        let cutting = now.of_works().objects.cutting;
        Asked {
            looks: now.footage_looks(),
            recipe: cutting.recipe(models.catalogue(), |model| models.folder(model)),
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
    use crate::engine::{
        format_trials::FormatTrials,
        ports::{LentCard, WindowCard, Workshop as _},
        shelves::Shelves,
    };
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

    /// Кадр или файл, который просит программа, ищет те же маски, что вырезала служба: рецепт у них один и меняется вместе с настройкой.
    #[test]
    fn frames_for_a_program_find_the_masks_of_the_service() {
        let (gpu, neural) = crate::session::works::fake::card();
        let lent = Arc::<LentCard>::default();
        let shelves = Shelves::within("/nonexistent");
        let trials = FormatTrials::within("/nonexistent".into(), "test card");
        let window = WindowCard {
            gpu: &gpu,
            neural: &neural,
            solids: None,
        };
        lent.lend(Some(window), &shelves, &trials);
        let home = SettingsHome::in_memory();
        let models = crate::session::works::fake::known_models();
        let shop = as_asked(&home, &models, lent, || None);
        let recipe = || shop.kit().unwrap().shelves.recipe;
        let cutting = chosen_in(&home).now().objects.cutting;
        let of_service = cutting.recipe(models.catalogue(), |model| models.folder(model));
        assert_eq!(*recipe(), of_service);
        assert!(of_service.follower.ends_with("edgetam"), "{of_service:?}");
        home.change_as_owner(kernel::Cause::kernel(), &home.now(), |settings| {
            settings.object_masks.edge_size = 720;
        });
        assert_eq!((recipe().detail, of_service.detail), (720, 1080));
    }
}
