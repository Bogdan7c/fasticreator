//! Клип, снятый вместе с поверхностью: смазан её движением, мягкий как кадр и под его светом. Всё, что
//! для этого нужно, уже посчитано вместе с накидкой.
use super::{
    geometry::shader_rows,
    passes::{self, EMPTY_SLOTS, PassRequest, Passes, Shader, Slots, TRANSPARENT},
};
use crate::{
    error::Result,
    timeline::{PixelSize, VeilFrame, VeilSight},
    veils::{CELLS, whole_view},
};
use gpu::{Format, Gpu, Graph, Image, Load, Purpose, Size, Texture};
use projection::{Projection, Quad};

/// Короче этого сдвига за выдержку, в пикселях, смаза не видно.
const LEAST_SMEAR: f64 = 0.4;
/// Дальше смаз складывают реже, чем через пиксель: он и так уже гладкий.
const MOST_PLACES: f64 = 48.0;
/// Мягкость самого рисунка клипа: он только что растянут по экрану.
const OWN_SOFTNESS: f64 = 0.5;
const LEAST_SOFTNESS: f64 = 0.25;
/// Больше у мягкости взять нельзя: измеренная у края предела может быть любой.
const MOST_SOFTNESS: f64 = 24.0;
/// Самый яркий свет на карте. Обычный — единица.
const BRIGHTEST: f32 = 4.0;

/// Что известно о кадре, на котором лежит клип.
pub(super) struct Footage<'a> {
    pub(super) frames: &'a [VeilFrame],
    pub(super) frame: usize,
    /// Какую часть кадра был открыт затвор.
    pub(super) shutter: f64,
    /// Мягкость в долях ширины картинки.
    pub(super) softness: f64,
    /// Свет по клеткам. `None` — обычный.
    pub(super) light: Option<Texture>,
}

/// Свет кадра картой для видеокарты.
pub(super) fn light_texture(gpu: &Gpu, gains: &[[f32; 4]]) -> Result<Texture> {
    let side = Size {
        width: CELLS as u32,
        height: CELLS as u32,
    };
    let numbers = gains.as_flattened().iter();
    let bytes: Vec<u8> = numbers
        .map(|gain| ((gain / BRIGHTEST).clamp(0.0, 1.0) * 65535.0).round() as u16)
        .flat_map(u16::to_le_bytes)
        .collect();
    Ok(gpu.upload_texture(Purpose::Table, side, Format::Rgba16, &bytes, CELLS * 8)?)
}

/// Что сделать с холстом, на котором один этот клип.
pub(super) struct Settling {
    /// Точка холста → где она через половину выдержки, и длина смаза в пикселях.
    smear: Option<(Projection, f64)>,
    /// В пикселях холста.
    softness: Option<f64>,
    light: Option<(Projection, Texture)>,
}

impl Settling {
    pub(super) fn new(
        footage: &Footage<'_>,
        sight: &VeilSight,
        project: PixelSize,
        output: PixelSize,
    ) -> Self {
        let (width, height) = (f64::from(project.width), f64::from(project.height));
        let on_canvas = |quad: Quad| quad.map(|[x, y]| [x / width + 0.5, y / height + 0.5]);
        let pixels = f64::from(output.width) / width;
        let here = footage.frames[footage.frame].surface;
        let smear = ahead(footage, sight).and_then(|ahead| {
            let away = ahead.0.iter().zip(&sight.on_frame.0);
            let longest = away
                .map(|(to, from)| (to[0] - from[0]).hypot(to[1] - from[1]) * 2.0 * pixels)
                .fold(0.0, f64::max);
            let way = Projection::between(&on_canvas(sight.on_frame), &on_canvas(ahead))?;
            (longest >= LEAST_SMEAR).then_some((way, longest))
        });
        let growth = (sight.on_frame.area() / here.area().max(f64::EPSILON)).sqrt();
        let softness = footage.softness * growth * pixels;
        // Мягкости складываются квадратами: добавляем только то, чего клипу не хватает.
        let missing = (softness.powi(2) - OWN_SOFTNESS.powi(2)).max(0.0).sqrt();
        let light = footage.light.clone().and_then(|light| {
            let square = Quad([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
            let view = on_canvas(whole_view(&sight.on_frame)?);
            Some((Projection::between(&view, &square)?, light))
        });
        Self {
            smear,
            softness: (missing >= LEAST_SOFTNESS).then_some(missing.min(MOST_SOFTNESS)),
            light,
        }
    }

    pub(super) fn apply(
        &self,
        passes: &mut Passes,
        graph: &mut Graph,
        layer: Image,
        output: PixelSize,
    ) -> Result<Image> {
        let mut layer = layer;
        let light = self.light.as_ref();
        let light = light.map(|(to_view, light)| (to_view, graph.external(light)));
        let mut pass = |shader, from, second, slots: Slots| -> Result<Image> {
            let target = passes::canvas(graph, output);
            let request = PassRequest {
                label: "Settle layer",
                shader,
                target,
                load: Load::Clear(TRANSPARENT),
                first: from,
                second,
                slots: &slots,
            };
            passes.add(graph, request)?;
            Ok(target)
        };
        if let Some((way, longest)) = &self.smear {
            let mut slots = with_rows(way);
            slots[3][0] = longest.ceil().clamp(2.0, MOST_PLACES) as f32;
            layer = pass(Shader::Smear, layer, None, slots)?;
        }
        if let Some(softness) = self.softness {
            let axes = [
                [1.0 / output.width as f32, 0.0],
                [0.0, 1.0 / output.height as f32],
            ];
            for [x, y] in axes {
                let mut slots = EMPTY_SLOTS;
                slots[0] = [x, y, softness as f32, 0.0];
                layer = pass(Shader::SoftenLayer, layer, None, slots)?;
            }
        }
        if let Some((to_view, light)) = light {
            let mut slots = with_rows(to_view);
            slots[3][0] = BRIGHTEST;
            layer = pass(Shader::Relight, layer, Some(light), slots)?;
        }
        Ok(layer)
    }
}

fn with_rows(way: &Projection) -> Slots {
    let mut slots = EMPTY_SLOTS;
    slots[..3].copy_from_slice(&shader_rows(way));
    slots
}

/// Углы поверхности на экране через половину выдержки. Выдержка стоит посередине кадра, поэтому
/// половиной раньше они там же, только в другую сторону.
fn ahead(footage: &Footage<'_>, sight: &VeilSight) -> Option<Quad> {
    let last = footage.frames.len() - 1;
    let before = footage.frame.saturating_sub(1);
    let after = (footage.frame + 1).min(last);
    if before == after {
        return None;
    }
    let to_frame = Projection::between(&footage.frames[footage.frame].surface, &sight.on_frame)?;
    let from = to_frame.apply_quad(&footage.frames[before].surface)?;
    let to = to_frame.apply_quad(&footage.frames[after].surface)?;
    let share = footage.shutter / 2.0 / (after - before) as f64;
    Some(Quad(std::array::from_fn(|corner| {
        [0, 1].map(|axis| {
            let change = to.0[corner][axis] - from.0[corner][axis];
            sight.on_frame.0[corner][axis] + change * share
        })
    })))
}
