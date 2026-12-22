//! Перевод эффектов таймлайна в шаги цепочки. Сами эффекты — файлы `shaders/effects`.
use super::{
    fusion::{Chain, Parameters, Step, Value},
    geometry::MaskSpace,
    layers::blend_number,
    lut::LutCache,
    mask::MaskCache,
    passes::Passes,
};
use crate::{
    error::Result,
    timeline::{BlendMode, MaskedEffect, PixelSize, VideoEffect, VisualStyle},
};
use gpu::{EmbeddedShader, Graph, Image};

/// Файл эффекта: имя нужно для правки на ходу, текст вшит в программу.
macro_rules! effect_file {
    ($name:literal) => {
        EmbeddedShader {
            file: concat!("effects/", $name, ".wgsl"),
            text: include_str!(concat!("shaders/effects/", $name, ".wgsl")),
        }
    };
}

const COLOR: EmbeddedShader = effect_file!("color");
const TINT: EmbeddedShader = effect_file!("tint");
const VIGNETTE: EmbeddedShader = effect_file!("vignette");
const BLUR: EmbeddedShader = effect_file!("blur");
const SHARPEN: EmbeddedShader = effect_file!("sharpen");
const DENOISE: EmbeddedShader = effect_file!("denoise");
const CHROMA_KEY: EmbeddedShader = effect_file!("chroma_key");
const LUT: EmbeddedShader = effect_file!("lut");
const FLIP: EmbeddedShader = effect_file!("flip");
const STRENGTH: EmbeddedShader = effect_file!("strength");
const MASKED: EmbeddedShader = effect_file!("masked");

/// Тёплый оттенок тонировки.
const TINT_COLOR: [f32; 3] = [1.25, 1.0, 0.72];
/// Больше шагов размытия за проход не делаем: при большом радиусе растёт расстояние шага.
const MAX_BLUR_STEPS: f64 = 24.0;

struct ColorValues {
    gain: f64,
    contrast: f64,
    saturation: f64,
    temperature: f64,
    highlights: f64,
    shadows: f64,
    tint: f64,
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

impl ColorValues {
    fn parameters(&self) -> Parameters {
        vec![
            number("gain", self.gain),
            number("contrast", self.contrast),
            number("saturation", self.saturation),
            number("temperature", self.temperature),
            number("highlights", self.highlights),
            number("shadows", self.shadows),
            number("tint", self.tint),
        ]
    }
}

fn number(name: &'static str, value: f64) -> (&'static str, Value) {
    (name, Value::One(value as f32))
}

/// Чем рисуются эффекты.
pub(super) struct Tools<'a> {
    pub(super) passes: &'a mut Passes,
    pub(super) luts: &'a mut LutCache,
    pub(super) masks: &'a mut MaskCache,
    pub(super) graph: &'a mut Graph,
}

/// Картинка, на которую ложатся эффекты.
pub(super) struct Ground {
    /// Сколько её пикселей приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    pub(super) space: MaskSpace,
}

/// Добавляет в цепочку эффекты по порядку, затем базовую коррекцию клипа.
pub(super) fn apply(
    chain: &mut Chain,
    tools: &mut Tools<'_>,
    effects: &[MaskedEffect],
    style: &VisualStyle,
    ground: &Ground,
) -> Result<()> {
    for MaskedEffect { effect, masks } in effects {
        let size = chain.size();
        let mask = tools
            .masks
            .picture(tools.passes, tools.graph, masks, &ground.space, size)?;
        // Снаружи маски останется картинка до эффекта.
        let untouched = match mask {
            Some(_) => Some(chain.settle(tools.passes, tools.graph)?),
            None => None,
        };
        let steps = match steps(tools, effect, size, ground.pixels_per_unit) {
            Ok(steps) => steps,
            Err(error) => {
                chain.fail(error);
                continue;
            }
        };
        for step in steps {
            chain.push(tools.passes, tools.graph, step)?;
        }
        if let Some(untouched) = untouched.filter(|untouched| !chain.is_still(*untouched)) {
            let step = strength(untouched, mask, 1.0, BlendMode::Normal);
            chain.push(tools.passes, tools.graph, step)?;
        }
    }
    if style.exposure_stops != 0.0 || style.saturation != 1.0 {
        let values = ColorValues {
            // Ступень экспозиции удваивает свет; сигнал сжат степенью 2.4.
            gain: 2f64.powf(style.exposure_stops / 2.4),
            saturation: style.saturation,
            ..NEUTRAL
        };
        let step = Step::new("Clip color", COLOR, values.parameters());
        chain.push(tools.passes, tools.graph, step)?;
    }
    Ok(())
}

/// Кладёт результат цепочки на нетронутую картинку: `amount` 0.0 — эффектов не видно, маска
/// ограничивает место, режим решает, как смешиваются цвета.
pub(super) fn strength(
    untouched: Image,
    mask: Option<Image>,
    amount: f64,
    mode: BlendMode,
) -> Step {
    let shader = if mask.is_some() { MASKED } else { STRENGTH };
    let parameters = vec![
        number("amount", amount),
        ("mode", Value::One(blend_number(mode))),
    ];
    Step::new("Layer strength", shader, parameters)
        .with_textures([untouched])
        .with_textures(mask)
}

fn steps(
    tools: &mut Tools<'_>,
    effect: &VideoEffect,
    size: PixelSize,
    pixels_per_unit: f64,
) -> Result<Vec<Step>> {
    let step = match effect {
        VideoEffect::ColorAdjust(adjust) => {
            let values = ColorValues {
                contrast: 1.0 + adjust.contrast * 0.6,
                temperature: adjust.temperature,
                highlights: adjust.highlights,
                shadows: adjust.shadows,
                tint: adjust.tint,
                ..NEUTRAL
            };
            Step::new("Color", COLOR, values.parameters())
        }
        VideoEffect::Monochrome => {
            let values = ColorValues {
                saturation: 0.0,
                ..NEUTRAL
            };
            Step::new("Monochrome", COLOR, values.parameters())
        }
        VideoEffect::Tint { strength } => {
            let color = ("color", Value::Three(TINT_COLOR));
            Step::new("Tint", TINT, vec![color, number("strength", *strength)])
        }
        VideoEffect::Vignette { strength } => {
            Step::new("Vignette", VIGNETTE, vec![number("strength", *strength)])
        }
        VideoEffect::Sharpen { amount } => {
            Step::new("Sharpen", SHARPEN, vec![number("amount", *amount)])
        }
        VideoEffect::Denoise { strength } => {
            Step::new("Denoise", DENOISE, vec![number("strength", *strength)])
        }
        VideoEffect::ChromaKey {
            color,
            similarity,
            softness,
        } => {
            let key =
                [color.red, color.green, color.blue].map(|channel| f32::from(channel) / 255.0);
            let parameters = vec![
                ("key", Value::Three(key)),
                number("similarity", *similarity),
                number("softness", *softness),
            ];
            Step::new("Chroma key", CHROMA_KEY, parameters)
        }
        VideoEffect::FlipHorizontal => flip([1.0, 0.0]),
        VideoEffect::FlipVertical => flip([0.0, 1.0]),
        VideoEffect::GaussianBlur { radius } => return Ok(blur(size, radius * pixels_per_unit)),
        VideoEffect::Lut { path } => {
            let table = tools.luts.load(tools.passes.gpu(), path)?;
            let side = number("side", f64::from(table.side));
            Step::new("LUT", LUT, vec![side]).with_textures([tools.graph.external(&table.texture)])
        }
    };
    Ok(vec![step])
}

fn flip(axes: [f32; 2]) -> Step {
    Step::new("Flip", FLIP, vec![("axes", Value::Two(axes))])
}

/// Размытие по горизонтали, затем по вертикали: так цена растёт линейно, а не квадратично.
pub(super) fn blur(size: PixelSize, radius: f64) -> Vec<Step> {
    if radius < 0.25 {
        return Vec::new();
    }
    // Радиус охватывает три сигмы; лишние шаги заменяет линейная выборка между пикселями.
    let steps = radius.ceil().clamp(1.0, MAX_BLUR_STEPS);
    let stride = radius / steps;
    let along = |direction: [f64; 2]| {
        let direction = direction.map(|part| part as f32);
        let parameters = vec![
            ("direction", Value::Two(direction)),
            number("sigma", steps / 3.0),
            number("radius", steps),
        ];
        Step::new("Blur", BLUR, parameters)
    };
    vec![
        along([stride / f64::from(size.width), 0.0]),
        along([0.0, stride / f64::from(size.height)]),
    ]
}
