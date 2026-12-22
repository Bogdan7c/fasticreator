//! Перевод эффектов таймлайна в проходы видеокарты.
use super::{
    lut::LutCache,
    passes::{EMPTY_SLOTS, PassRequest, Passes, Shader, Slots, TRANSPARENT, canvas},
};
use crate::{
    error::{EngineError, Result},
    timeline::{PixelSize, VideoEffect, VisualStyle},
};
use gpu::{Graph, Image, Load};

/// Номера эффектов в `effect.wgsl`.
#[derive(Clone, Copy)]
enum EffectPass {
    Color = 0,
    Tint = 1,
    Vignette = 2,
    Blur = 3,
    Sharpen = 4,
    Denoise = 5,
    ChromaKey = 6,
    Lut = 7,
    Flip = 8,
}

/// Тёплый оттенок тонировки.
const TINT_COLOR: [f32; 3] = [1.25, 1.0, 0.72];
/// Больше шагов размытия за проход не делаем: при большом радиусе растёт расстояние шага.
const MAX_BLUR_STEPS: f64 = 24.0;

/// Собранная картинка слоя вместе с размером.
#[derive(Clone, Copy)]
pub(super) struct Picture {
    pub(super) image: Image,
    pub(super) size: PixelSize,
}

struct ColorValues {
    gain: f64,
    contrast: f64,
    saturation: f64,
    temperature: f64,
    highlights: f64,
    shadows: f64,
    tint: f64,
}

fn slots(pass: EffectPass, size: PixelSize) -> Slots {
    let mut slots = EMPTY_SLOTS;
    slots[0] = [
        pass as u8 as f32,
        0.0,
        1.0 / size.width as f32,
        1.0 / size.height as f32,
    ];
    slots
}

fn color_slots(size: PixelSize, values: &ColorValues) -> Slots {
    let mut slots = slots(EffectPass::Color, size);
    slots[1] = [
        values.gain as f32,
        values.contrast as f32,
        values.saturation as f32,
        values.temperature as f32,
    ];
    slots[2] = [
        values.highlights as f32,
        values.shadows as f32,
        values.tint as f32,
        0.0,
    ];
    slots
}

const NEUTRAL: ColorValues = ColorValues {
    gain: 1.0,
    contrast: 1.0,
    saturation: 1.0,
    temperature: 0.0,
    highlights: 0.0,
    shadows: 0.0,
    tint: 0.0,
};

/// Применяет эффекты по порядку, затем базовую коррекцию клипа. Эффект, который применить
/// не удалось, пропускается и попадает в список ошибок: картинка без него лучше чёрного экрана.
/// `pixels_per_unit` — сколько пикселей картинки приходится на пиксель проекта.
pub(super) fn apply(
    passes: &mut Passes,
    luts: &mut LutCache,
    graph: &mut Graph,
    mut picture: Picture,
    effects: &[VideoEffect],
    style: &VisualStyle,
    pixels_per_unit: f64,
) -> (Picture, Vec<EngineError>) {
    let mut errors = Vec::new();
    for effect in effects {
        match apply_one(passes, luts, graph, picture, effect, pixels_per_unit) {
            Ok(changed) => picture = changed,
            Err(error) => errors.push(error),
        }
    }
    if style.exposure_stops != 0.0 || style.saturation != 1.0 {
        let values = ColorValues {
            // Ступень экспозиции удваивает свет; сигнал сжат степенью 2.4.
            gain: 2f64.powf(style.exposure_stops / 2.4),
            saturation: style.saturation,
            ..NEUTRAL
        };
        let slots = color_slots(picture.size, &values);
        match run(passes, graph, "Clip color", picture, None, &slots) {
            Ok(changed) => picture = changed,
            Err(error) => errors.push(error),
        }
    }
    (picture, errors)
}

fn run(
    passes: &mut Passes,
    graph: &mut Graph,
    label: &str,
    picture: Picture,
    second: Option<Image>,
    slots: &Slots,
) -> Result<Picture> {
    let output = canvas(graph, picture.size);
    passes.add(
        graph,
        PassRequest {
            label,
            shader: Shader::Effect,
            target: output,
            load: Load::Clear(TRANSPARENT),
            first: picture.image,
            second,
            slots,
        },
    )?;
    Ok(Picture {
        image: output,
        size: picture.size,
    })
}

fn apply_one(
    passes: &mut Passes,
    luts: &mut LutCache,
    graph: &mut Graph,
    picture: Picture,
    effect: &VideoEffect,
    pixels_per_unit: f64,
) -> Result<Picture> {
    let size = picture.size;
    let parameters = match effect {
        VideoEffect::ColorAdjust(adjust) => color_slots(
            size,
            &ColorValues {
                contrast: 1.0 + adjust.contrast * 0.6,
                temperature: adjust.temperature,
                highlights: adjust.highlights,
                shadows: adjust.shadows,
                tint: adjust.tint,
                ..NEUTRAL
            },
        ),
        VideoEffect::Monochrome => color_slots(
            size,
            &ColorValues {
                saturation: 0.0,
                ..NEUTRAL
            },
        ),
        VideoEffect::Tint { strength } => {
            let mut slots = slots(EffectPass::Tint, size);
            slots[1] = [
                TINT_COLOR[0],
                TINT_COLOR[1],
                TINT_COLOR[2],
                *strength as f32,
            ];
            slots
        }
        VideoEffect::Vignette { strength } => with_first(EffectPass::Vignette, size, *strength),
        VideoEffect::Sharpen { amount } => with_first(EffectPass::Sharpen, size, *amount),
        VideoEffect::Denoise { strength } => with_first(EffectPass::Denoise, size, *strength),
        VideoEffect::ChromaKey {
            color,
            similarity,
            softness,
        } => {
            let mut slots = slots(EffectPass::ChromaKey, size);
            slots[1] = [
                f32::from(color.red) / 255.0,
                f32::from(color.green) / 255.0,
                f32::from(color.blue) / 255.0,
                *similarity as f32,
            ];
            slots[2][0] = *softness as f32;
            slots
        }
        VideoEffect::FlipHorizontal => flip(size, [1.0, 0.0]),
        VideoEffect::FlipVertical => flip(size, [0.0, 1.0]),
        VideoEffect::GaussianBlur { radius } => {
            return blur(passes, graph, picture, radius * pixels_per_unit);
        }
        VideoEffect::Lut { path } => {
            let table = luts.load(passes.gpu(), path)?;
            let slots = with_first(EffectPass::Lut, size, f64::from(table.side));
            let table = graph.external(&table.texture);
            return run(passes, graph, label(effect), picture, Some(table), &slots);
        }
    };
    run(passes, graph, label(effect), picture, None, &parameters)
}

/// Подпись эффекта для профайлера.
const fn label(effect: &VideoEffect) -> &'static str {
    match effect {
        VideoEffect::ColorAdjust(_) => "Color",
        VideoEffect::Tint { .. } => "Tint",
        VideoEffect::Monochrome => "Monochrome",
        VideoEffect::Vignette { .. } => "Vignette",
        VideoEffect::GaussianBlur { .. } => "Blur",
        VideoEffect::Sharpen { .. } => "Sharpen",
        VideoEffect::Denoise { .. } => "Denoise",
        VideoEffect::ChromaKey { .. } => "Chroma key",
        VideoEffect::Lut { .. } => "LUT",
        VideoEffect::FlipHorizontal | VideoEffect::FlipVertical => "Flip",
    }
}

fn with_first(pass: EffectPass, size: PixelSize, value: f64) -> Slots {
    let mut slots = slots(pass, size);
    slots[1][0] = value as f32;
    slots
}

fn flip(size: PixelSize, axes: [f32; 2]) -> Slots {
    let mut slots = slots(EffectPass::Flip, size);
    slots[1] = [axes[0], axes[1], 0.0, 0.0];
    slots
}

/// Размытие по горизонтали, затем по вертикали: так цена растёт линейно, а не квадратично.
fn blur(
    passes: &mut Passes,
    graph: &mut Graph,
    mut picture: Picture,
    radius: f64,
) -> Result<Picture> {
    if radius < 0.25 {
        return Ok(picture);
    }
    // Радиус охватывает три сигмы; лишние шаги заменяет линейная выборка между пикселями.
    let steps = radius.ceil().clamp(1.0, MAX_BLUR_STEPS);
    let stride = radius / steps;
    for horizontal in [true, false] {
        let mut slots = slots(EffectPass::Blur, picture.size);
        let (x, y) = if horizontal {
            (stride / f64::from(picture.size.width), 0.0)
        } else {
            (0.0, stride / f64::from(picture.size.height))
        };
        slots[1] = [x as f32, y as f32, (steps / 3.0) as f32, steps as f32];
        picture = run(passes, graph, "Blur", picture, None, &slots)?;
    }
    Ok(picture)
}
