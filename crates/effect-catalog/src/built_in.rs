//! Эффекты, которые приходят вместе с программой. Описаны они так же, как любые другие.
use crate::{Effect, EffectFiles, Role, description::Drawing};
use property::{Id, Knob};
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
const FOLDERS: [Folder; 20] = [
    folder!("gaussian_blur", "blur.wgsl"),
    folder!("pixelate", "pixelate.wgsl"),
    folder!("sharpen", "sharpen.wgsl"),
    folder!("denoise", "denoise.wgsl"),
    folder!("chroma_key", "chroma_key.wgsl"),
    folder!("vignette", "vignette.wgsl"),
    folder!("flip_horizontal", "flip.wgsl"),
    folder!("flip_vertical", "flip.wgsl"),
    folder!("warp", "warp.wgsl"),
    folder!("ripples", "ripples.wgsl"),
    folder!("correction", "correction.wgsl"),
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

/// Переходы в том же порядке.
const CUTS: [Folder; 8] = [
    folder!("cross_dissolve", "dissolve.wgsl"),
    folder!("fade_black", "fade.wgsl"),
    folder!("fade_white", "fade.wgsl"),
    folder!("wipe", "wipe.wgsl"),
    folder!("slide", "slide.wgsl"),
    folder!("circle_open", "circle.wgsl"),
    folder!("zoom_in", "zoom.wgsl"),
    folder!("blur", "blur.wgsl", "dissolve.wgsl"),
];

fn files((description, shaders): Folder) -> EffectFiles {
    EffectFiles::new(description, shaders.iter().copied())
}

static EFFECTS: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| read_all(&FOLDERS));
static TRANSITIONS: LazyLock<Vec<Arc<Effect>>> = LazyLock::new(|| read_all(&CUTS));

/// Ручки, которые программа добавляет сама: доля эффекта и темп перехода.
static COMMON: LazyLock<[Knob; 2]> = LazyLock::new(|| {
    let text = include_str!("../built_in/common.toml");
    let read = property::description::read_list(text).map(TryInto::try_into);
    #[expect(
        clippy::expect_used,
        reason = "описание встроено в программу и проверено тестом"
    )]
    let knobs = read.expect("общие ручки описаны верно").expect("их две");
    knobs
});

/// Ручка, которую рендер применяет сам, что бы ни рисовал шейдер.
pub(crate) fn common_knob(role: Role) -> &'static Knob {
    let [mix, pace] = &*COMMON;
    match role {
        Role::Clip => mix,
        Role::Cut => pace,
    }
}

fn read_all(folders: &[Folder]) -> Vec<Arc<Effect>> {
    let read = |folder: &Folder| match Effect::from_files(files(*folder)) {
        Ok(effect) => Some(Arc::new(effect)),
        Err(error) => {
            // Тест ниже не пропускает такие описания в сборку.
            debug_assert!(false, "встроенный эффект описан с ошибкой: {error}");
            None
        }
    };
    folders.iter().filter_map(read).collect()
}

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

pub fn transitions() -> &'static [Arc<Effect>] {
    &TRANSITIONS
}

/// Эффект или переход: имена у них общие.
pub fn effect(id: Id) -> Option<&'static Arc<Effect>> {
    let mut known = EFFECTS.iter().chain(TRANSITIONS.iter());
    known.find(|effect| effect.id() == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_built_in_description_is_correct() {
        for folder in FOLDERS.into_iter().chain(CUTS) {
            if let Err(error) = Effect::from_files(files(folder)) {
                panic!("{error}\n{}", folder.0);
            }
        }
        let common = [Role::Clip, Role::Cut].map(|role| common_knob(role).id().as_str());
        assert_eq!(common, [crate::effect::MIX, crate::effect::PACE]);
        assert!(effect(lut().id()).is_none());
        assert_eq!(effect(gaussian_blur().id()), Some(gaussian_blur()));
        let all = effects().iter().chain(transitions());
        let ids: HashSet<_> = all.map(|effect| effect.id()).collect();
        assert_eq!(
            ids.len(),
            FOLDERS.len() + CUTS.len(),
            "имена не повторяются"
        );
        let is_on_cut = |effect: &Arc<Effect>| effect.role() == Role::Cut;
        assert!(transitions().iter().all(is_on_cut) && !effects().iter().any(is_on_cut));
    }
}
