//! Эффекты, которые приходят вместе с программой. Описаны они так же, как любые другие.
use crate::{Effect, Id};
use std::sync::{Arc, LazyLock};

macro_rules! descriptions {
    ($($folder:literal),* $(,)?) => {
        [$(include_str!(concat!("../built_in/", $folder, "/effect.toml"))),*]
    };
}

/// Порядок — тот, в котором эффекты стоят в библиотеке.
const DESCRIPTIONS: [&str; 15] = descriptions![
    "gaussian_blur",
    "sharpen",
    "denoise",
    "chroma_key",
    "vignette",
    "flip_horizontal",
    "flip_vertical",
    "color_adjust",
    "tint",
    "monochrome",
    "equalizer",
    "compressor",
    "noise_reduction",
    "high_pass",
    "low_pass",
];

static EFFECTS: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| {
    let read = |text: &&str| match Effect::from_toml(text) {
        Ok(effect) => Some(Arc::new(effect)),
        Err(error) => {
            // Тест ниже не пропускает такие описания в сборку.
            debug_assert!(false, "встроенный эффект описан с ошибкой: {error}");
            None
        }
    };
    DESCRIPTIONS.iter().filter_map(read).collect()
});

/// Таблица цвета. В списке эффектов её нет: без самой таблицы назначать нечего.
static LUT: LazyLock<Arc<Effect>> = LazyLock::new(|| {
    let read = Effect::from_toml(include_str!("../built_in/lut/effect.toml"));
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let effect = read.expect("таблица цвета описана верно");
    Arc::new(effect)
});

pub fn lut() -> &'static Arc<Effect> {
    &LUT
}

pub fn effects() -> &'static [Arc<Effect>] {
    &EFFECTS
}

pub fn effect(id: Id) -> Option<&'static Arc<Effect>> {
    EFFECTS.iter().find(|effect| effect.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_built_in_description_is_correct() {
        for text in DESCRIPTIONS {
            if let Err(error) = Effect::from_toml(text) {
                panic!("{error}\n{text}");
            }
        }
        assert!(effect(lut().id()).is_none());
        let ids: HashSet<_> = effects().iter().map(|effect| effect.id()).collect();
        assert_eq!(ids.len(), DESCRIPTIONS.len(), "имена не повторяются");
    }
}
