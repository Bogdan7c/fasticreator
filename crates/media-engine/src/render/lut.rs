//! Таблицы цвета в видеопамяти. Кривая лежит строками, куб — лентой срезов по синему.
use super::fusion::{Parameters, Value};
use crate::{
    error::Result,
    journal::{Lookups, uploading_table},
};
use color::{Domain, Lut, Rgb, Stage};
use gpu::{Format, Gpu, Purpose, Size, Texture};
use std::sync::{Arc, Weak};
use trace::FrameTrace;

/// Точек кривой в одной строке: длинная кривая в одну строку текстуры не помещается.
const CURVE_ROW: u32 = 4096;

/// Таблица, готовая к рисованию.
#[derive(Clone)]
pub(super) struct LutTexture {
    /// Ступень, которой у таблицы нет, занимает одну точку и не читается.
    pub(super) curve: Texture,
    pub(super) cube: Texture,
    shape: Shape,
}

/// Чего шейдер не узнает из самих текстур. Ноль точек — ступени нет.
#[derive(Clone, Copy)]
struct Shape {
    curve_points: u32,
    curve_domain: Domain,
    cube_side: u32,
    cube_domain: Domain,
}

impl LutTexture {
    fn upload(gpu: &Gpu, lut: &Lut) -> Result<Self> {
        let domain = |stage: Option<&Stage>| stage.map_or(Domain::UNIT, Stage::domain);
        let side = |stage: Option<&Stage>| stage.map_or(0, Stage::side);
        let cube_domain = domain(lut.cube());
        // Ответ кривой сразу кладётся на отрезок куба: так он не выходит за 0..1 текстуры.
        let curve = lut.curve().map(|curve| {
            let colors = curve.colors().iter();
            let colors = colors.map(|color| cube_domain.place(color.map(f64::from)));
            (rows(curve.side()), colors.collect::<Vec<_>>())
        });
        let cube = lut.cube().map(|cube| {
            let side = cube.side();
            (Size::new(side * side, side), strip(cube))
        });
        let has_curve = curve.is_some();
        Ok(Self {
            curve: texture(gpu, curve)?,
            cube: texture(gpu, cube)?,
            shape: Shape {
                curve_points: side(lut.curve()),
                curve_domain: domain(lut.curve()),
                cube_side: side(lut.cube()),
                cube_domain: if has_curve { Domain::UNIT } else { cube_domain },
            },
        })
    }

    pub(super) fn parameters(&self) -> Parameters {
        let shape = self.shape;
        let scale = |domain: Domain| {
            std::array::from_fn(|channel| 1.0 / (domain.high[channel] - domain.low[channel]))
        };
        vec![
            ("curve_points", Value::One(shape.curve_points as f32)),
            ("curve_low", Value::Three(shape.curve_domain.low)),
            ("curve_scale", Value::Three(scale(shape.curve_domain))),
            ("cube_side", Value::One(shape.cube_side as f32)),
            ("cube_low", Value::Three(shape.cube_domain.low)),
            ("cube_scale", Value::Three(scale(shape.cube_domain))),
        ]
    }
}

/// Загруженные таблицы. Держатся, пока таблица нужна документу или его истории.
#[derive(Default)]
pub(super) struct LutCache {
    known: Vec<(Weak<Lut>, LutTexture)>,
    pub(super) tables_seen: Lookups,
    /// Кадр, ради которого сейчас ищут таблицу.
    pub(super) frame: FrameTrace,
}

impl LutCache {
    pub(super) fn load(&mut self, gpu: &Gpu, lut: &Arc<Lut>) -> Result<LutTexture> {
        let mut known = self.known.iter();
        if let Some((_, table)) = known.find(|(known, _)| known.as_ptr() == Arc::as_ptr(lut)) {
            self.tables_seen.hit();
            return Ok(table.clone());
        }
        self.tables_seen.miss();
        self.known.retain(|(known, _)| known.strong_count() > 0);
        let stages = [lut.curve(), lut.cube()].into_iter().flatten();
        let points = stages.map(|stage| stage.colors().len()).sum();
        let uploading = uploading_table(points, self.frame);
        let table = LutTexture::upload(gpu, lut)?;
        uploading.end();
        self.known.push((Arc::downgrade(lut), table.clone()));
        Ok(table)
    }
}

fn rows(points: u32) -> Size {
    Size::new(points.min(CURVE_ROW), points.div_ceil(CURVE_ROW))
}

/// Куб лентой: ширина — все срезы по синему подряд, высота — зелёный.
fn strip(cube: &Stage) -> Vec<Rgb> {
    let side = cube.side() as usize;
    let place = |index: usize| {
        let (green, blue, red) = (index / (side * side), index / side % side, index % side);
        cube.colors()[red + side * (green + side * blue)].map(f64::from)
    };
    (0..cube.colors().len()).map(place).collect()
}

/// Кладёт цвета в видеопамять; без них — одну чёрную точку.
fn texture(gpu: &Gpu, stage: Option<(Size, Vec<Rgb>)>) -> Result<Texture> {
    let (size, colors) = stage.unwrap_or_else(|| (Size::new(1, 1), vec![[0.0; 3]]));
    // Экран всё равно не покажет больше единицы, а целые числа точнее дробных той же длины.
    let channel = |value: f64| (value.clamp(0.0, 1.0) * f64::from(u16::MAX)).round() as u16;
    let mut pixels: Vec<[u16; 4]> = colors
        .iter()
        .map(|color| {
            let [red, green, blue] = color.map(channel);
            [red, green, blue, u16::MAX]
        })
        .collect();
    // Последняя строка кривой бывает неполной.
    pixels.resize((size.width * size.height) as usize, [0; 4]);
    let format = Format::Rgba16;
    let stride = size.width as usize * format.bytes_per_pixel();
    let bytes = bytemuck::cast_slice(&pixels);
    Ok(gpu.upload_texture(Purpose::Table, size, format, bytes, stride)?)
}
