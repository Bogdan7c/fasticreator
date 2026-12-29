//! Как считать для чужих программ: настройки спрашивают в миг просьбы, и дорога у окна и у службы одна.
use super::SettingsHome;
use crate::engine::ports::{AsAsked, Asked, Card};
use std::sync::Arc;

/// Мастерская на этой видеокарте, которая считает так, как человек просит прямо сейчас. Сменить настройку мог и сам заказчик,
/// мгновением раньше: ждать, пока о ней вспомнит окно, ему незачем.
pub fn as_asked<Shop: Card>(settings: &SettingsHome, shop: Arc<Shop>) -> AsAsked<Shop> {
    let settings = settings.clone();
    AsAsked::new(shop, move |trials| {
        let now = settings.now();
        Asked {
            looks: now.footage_looks(),
            prepared: now.render_cache.style(trials),
        }
    })
}
