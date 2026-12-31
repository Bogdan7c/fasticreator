//! Перевод готового холста в YUV для кодера.
use super::{
    passes::{EMPTY_SLOTS, Shader, Slots},
    source::matrix_name,
    upload::{Layout, Samples, shared_planes},
};
use crate::error::{EngineError, Result};
use ffmpeg_next::format::Pixel;

/// Веса красного и синего в яркости BT.709.
const RED_WEIGHT: f64 = 0.2126;
const BLUE_WEIGHT: f64 = 0.0722;
/// Диапазон обычного видео в кодах 8 бит: яркость 16..235, цвет 16..240 вокруг 128.
const LUMA_SPAN: f64 = 219.0;
const LUMA_OFFSET: f64 = 16.0;
const CHROMA_SPAN: f64 = 224.0;
const CHROMA_OFFSET: f64 = 128.0;

/// Как записан сигнал в готовом файле. Имена выведены из тех же чисел, которыми его пишут.
pub(super) fn written_matrix() -> &'static str {
    matrix_name(RED_WEIGHT)
}

pub(super) const WRITTEN_RANGE: &str = if LUMA_OFFSET == 0.0 {
    "full"
} else {
    "limited"
};

/// Чем рисуется одна плоскость кадра кодера.
pub(super) struct EncodedPlane {
    pub(super) shader: Shader,
    pub(super) slots: Slots,
}

/// Плоскости кадра в том порядке, в котором они лежат у кодера.
pub(super) fn planes_of(format: Pixel) -> Result<Vec<EncodedPlane>> {
    let layout = shared_planes(format)?;
    let [luma, blue, red] = rows(layout.samples);
    let single = |row| EncodedPlane {
        shader: Shader::LumaPlane,
        slots: slots([row, [0.0; 4], [0.0; 4]]),
    };
    match layout.layout {
        Layout::Paired => Ok(vec![
            single(luma),
            EncodedPlane {
                shader: Shader::ChromaPlane,
                slots: slots([[0.0; 4], blue, red]),
            },
        ]),
        Layout::Planar => Ok(vec![single(luma), single(blue), single(red)]),
        Layout::PlanarAlpha | Layout::Rgba => Err(EngineError::Encode(format!(
            "кадр {format:?} кодеру не рисуют"
        ))),
    }
}

fn slots(rows: [[f32; 4]; 3]) -> Slots {
    let mut slots = EMPTY_SLOTS;
    slots[..rows.len()].copy_from_slice(&rows);
    slots
}

/// Строки Y, Cb и Cr для `output.wgsl`: цвета сигнала → число в текстуре.
fn rows(samples: Samples) -> [[f32; 4]; 3] {
    // Коды 8 бит в коды глубины кадра, а их — в долю, которую хранит текстура.
    let code = f64::from(1u32 << (samples.depth - 8)) / samples.codes_in_one();
    let luma = [RED_WEIGHT, 1.0 - RED_WEIGHT - BLUE_WEIGHT, BLUE_WEIGHT];
    // Цветность — разность канала и яркости, приведённая к размаху 1.
    let chroma = |channel: usize, weight: f64| {
        let mut row = luma.map(|part| -part / (2.0 * (1.0 - weight)));
        row[channel] += 1.0 / (2.0 * (1.0 - weight));
        row
    };
    let pack = |row: [f64; 3], span: f64, offset: f64| {
        [row[0] * span, row[1] * span, row[2] * span, offset].map(|number| (number * code) as f32)
    };
    [
        pack(luma, LUMA_SPAN, LUMA_OFFSET),
        pack(chroma(2, BLUE_WEIGHT), CHROMA_SPAN, CHROMA_OFFSET),
        pack(chroma(0, RED_WEIGHT), CHROMA_SPAN, CHROMA_OFFSET),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Число, которое кодер прочтёт в первой плоскости.
    fn luma_code(format: Pixel, signal: f64, unit: f64) -> f64 {
        let row = planes_of(format).unwrap()[0].slots[0].map(f64::from);
        ((row[0] + row[1] + row[2]) * signal + row[3]) * unit
    }

    #[test]
    fn black_and_white_take_their_exact_codes_at_any_depth() {
        // P010 держит десять бит сверху, поэтому код в нём умножен на 64.
        let cases = [
            (Pixel::NV12, 255.0, [16.0, 235.0]),
            (Pixel::P010LE, 65535.0 / 64.0, [64.0, 940.0]),
            (Pixel::YUV422P10LE, 65535.0, [64.0, 940.0]),
        ];
        for (format, unit, [black, white]) in cases {
            assert!(
                (luma_code(format, 0.0, unit) - black).abs() < 0.01,
                "{format:?}"
            );
            assert!(
                (luma_code(format, 1.0, unit) - white).abs() < 0.01,
                "{format:?}"
            );
        }
        assert_eq!(planes_of(Pixel::NV12).unwrap().len(), 2);
        assert_eq!(planes_of(Pixel::YUV422P10LE).unwrap().len(), 3);
        assert!(planes_of(Pixel::RGBA).is_err());
    }
}
