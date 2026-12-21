//! Перевод готового холста в YUV для кодера.
use super::passes::{EMPTY_SLOTS, Slots};

/// Веса красного и синего в яркости BT.709.
const RED_WEIGHT: f64 = 0.2126;
const BLUE_WEIGHT: f64 = 0.0722;
/// Диапазон обычного видео в 8 битах: яркость 16..235, цвет 16..240 вокруг 128.
const LUMA_SPAN: f64 = 219.0 / 255.0;
const LUMA_OFFSET: f64 = 16.0 / 255.0;
const CHROMA_SPAN: f64 = 224.0 / 255.0;
const CHROMA_OFFSET: f64 = 128.0 / 255.0;

/// Строки Y, Cb и Cr для `output.wgsl`.
pub(super) fn yuv_slots() -> Slots {
    let luma = [RED_WEIGHT, 1.0 - RED_WEIGHT - BLUE_WEIGHT, BLUE_WEIGHT];
    // Цветность — разность канала и яркости, приведённая к размаху 1.
    let chroma = |channel: usize, weight: f64| {
        let mut row = luma.map(|part| -part / (2.0 * (1.0 - weight)));
        row[channel] += 1.0 / (2.0 * (1.0 - weight));
        row
    };
    let pack = |row: [f64; 3], span: f64, offset: f64| {
        [
            (row[0] * span) as f32,
            (row[1] * span) as f32,
            (row[2] * span) as f32,
            offset as f32,
        ]
    };
    let mut slots = EMPTY_SLOTS;
    slots[0] = pack(luma, LUMA_SPAN, LUMA_OFFSET);
    slots[1] = pack(chroma(2, BLUE_WEIGHT), CHROMA_SPAN, CHROMA_OFFSET);
    slots[2] = pack(chroma(0, RED_WEIGHT), CHROMA_SPAN, CHROMA_OFFSET);
    slots
}
