//! Общие средства тестов программы: всё от документа и то, что знает о движке.

pub(crate) use document::test_support::*;

/// Число ручки эффекта, который дошёл до движка.
pub(crate) fn engine_knob(effect: &media_engine::timeline::VideoEffect, name: &str) -> f32 {
    let media_engine::timeline::VideoEffect::Catalog { settings, .. } = effect else {
        panic!("ожидался эффект каталога: {effect:?}");
    };
    let value = settings.value(knob(name)).and_then(|value| value.number());
    value.unwrap_or_else(|| panic!("нет числа {name}: {effect:?}"))
}
