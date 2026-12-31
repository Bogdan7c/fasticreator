//! Сколько стоит процессору секунда звука в `sound.measure`: спектр, огибающая, настоящий пик.
//!
//! Считает их процессор, потому что отсчёты уже у него: их только что свёл микшер, и ради чисел их пришлось бы везти на видеокарту. По
//! правилу «GPU-first» у такой работы обязаны быть замер и причина; причина записана в `docs/media-engine.md`.
use crate::{rows::Row, spread::Spread};
use media_engine::{analysis::SoundMeter, timeline::AudioFormat};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

const FORMAT: AudioFormat = AudioFormat {
    sample_rate: 48_000,
    channels: 2,
};
const SECONDS: usize = 12;
/// Столько частей огибающей просят самое большее.
const PARTS: usize = 1_000;
/// Микшер отдаёт звук такими кусками.
const BLOCK: usize = 1_024;

pub fn row() -> Row {
    let frames = FORMAT.sample_rate as usize;
    // Шум: тишина могла бы стоить меньше.
    let mut noise = 0x2545_F491_u32;
    let sound: Vec<f32> = (0..frames * 2)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            (noise as f32 / u32::MAX as f32 - 0.5) * 0.2
        })
        .collect();
    let times = (0..SECONDS).map(|_| {
        let began = Instant::now();
        let mut meter = SoundMeter::new(FORMAT, frames, PARTS);
        for block in sound.chunks(BLOCK * 2) {
            meter.push(block);
        }
        black_box(meter.finish());
        began.elapsed()
    });
    let times: Vec<Duration> = times.collect();
    let Some(spread) = Spread::of(times) else {
        return Row::unknown(
            "measure_price",
            "секунда звука в sound.measure",
            "замер не вышел",
        );
    };
    Row::measured("measure_price", "секунда звука в sound.measure: спектр, огибающая, настоящий пик", spread.ninety_nine(), "мс")
        .spread(&spread)
        .at_most(20.0, "предложен: минута звука, предел одной просьбы по умолчанию, — это чуть больше секунды ожидания")
}
