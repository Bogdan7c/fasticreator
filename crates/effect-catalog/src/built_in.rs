//! Эффекты, которые приходят вместе с программой. Описаны они так же, как любые другие.
use crate::{Effect, EffectFiles, Id, description::Drawing};
use std::sync::{Arc, LazyLock};

/// Файлы эффекта, вшитые в программу: папка и шейдеры, которые в ней лежат.
macro_rules! folder {
    ($folder:literal $(, $shader:literal)*) => {
        (
            include_str!(concat!("../built_in/", $folder, "/effect.toml")),
            &[$((
                $shader,
                include_str!(concat!("../built_in/", $folder, "/", $shader)),
            )),*],
        )
    };
}

type Folder = (&'static str, &'static [(&'static str, &'static str)]);

/// Порядок — тот, в котором эффекты стоят в библиотеке.
const FOLDERS: [Folder; 18] = [
    folder!("gaussian_blur", "blur.wgsl"),
    folder!("sharpen", "sharpen.wgsl"),
    folder!("denoise", "denoise.wgsl"),
    folder!("chroma_key", "chroma_key.wgsl"),
    folder!("vignette", "vignette.wgsl"),
    folder!("flip_horizontal", "flip.wgsl"),
    folder!("flip_vertical", "flip.wgsl"),
    folder!("warp", "warp.wgsl"),
    folder!("color_adjust", "color.wgsl"),
    folder!("curves", "curves.wgsl"),
    folder!("tint", "tint.wgsl"),
    folder!("monochrome", "monochrome.wgsl"),
    folder!("gradient_map", "gradient_map.wgsl"),
    folder!("equalizer"),
    folder!("compressor"),
    folder!("noise_reduction"),
    folder!("high_pass"),
    folder!("low_pass"),
];

fn files((description, shaders): Folder) -> EffectFiles {
    EffectFiles::new(description, shaders.iter().copied())
}

static EFFECTS: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| {
    let read = |folder: &Folder| match Effect::from_files(files(*folder)) {
        Ok(effect) => Some(Arc::new(effect)),
        Err(error) => {
            // Тест ниже не пропускает такие описания в сборку.
            debug_assert!(false, "встроенный эффект описан с ошибкой: {error}");
            None
        }
    };
    FOLDERS.iter().filter_map(read).collect()
});

/// Таблица цвета. В списке эффектов её нет: без самой таблицы назначать нечего.
static LUT: LazyLock<Arc<Effect>> = LazyLock::new(|| {
    let read = Effect::read(files(folder!("lut")), Drawing::ByRenderer);
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let effect = read.expect("таблица цвета описана верно");
    Arc::new(effect)
});

/// Размытие: оно нужно и самому рендеру — для теней титров и перехода.
static GAUSSIAN_BLUR: LazyLock<Arc<Effect>> = LazyLock::new(|| {
    let read = Effect::from_files(files(folder!("gaussian_blur", "blur.wgsl")));
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let effect = read.expect("размытие описано верно");
    Arc::new(effect)
});

pub fn gaussian_blur() -> &'static Arc<Effect> {
    &GAUSSIAN_BLUR
}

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
        for folder in FOLDERS {
            if let Err(error) = Effect::from_files(files(folder)) {
                panic!("{error}\n{}", folder.0);
            }
        }
        assert!(effect(lut().id()).is_none());
        assert_eq!(effect(gaussian_blur().id()), Some(gaussian_blur()));
        let ids: HashSet<_> = effects().iter().map(|effect| effect.id()).collect();
        assert_eq!(ids.len(), FOLDERS.len(), "имена не повторяются");
    }
}
