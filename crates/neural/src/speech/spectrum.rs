//! Спектр речи, каким его видит Whisper: окна по 25 мс через 10 мс, полосы слуха, логарифм.
use super::{HOP, ROWS, WINDOW_SAMPLES};
use crate::{
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
};
use std::f64::consts::TAU;

/// Отсчётов в окне.
const WINDOW: usize = 400;
/// Частот в спектре окна.
const BINS: usize = WINDOW / 2 + 1;
const RATE: f64 = super::RATE as f64;

/// Звук рядами по 20 мс превращается в полосы: два момента в ряду, `bands` чисел в моменте.
pub(super) fn hear(network: &mut NetworkBuilder<'_>, sound: TensorId, bands: u32) -> TensorId {
    let circle = |step: usize| TAU * step as f64 / WINDOW as f64;
    let window: Vec<f32> = (0..WINDOW)
        .map(|step| (0.5 - 0.5 * circle(step).cos()) as f32)
        .collect();
    let wave: Vec<[f32; 2]> = (0..WINDOW)
        .map(|step| [circle(step).cos() as f32, circle(step).sin() as f32])
        .collect();
    let (window, wave) = (network.table(&window), network.table(&wave));
    let filters = network.table(&filters(bands as usize));
    let both = |channels| Shape {
        places: 2,
        channels,
    };
    let bins = number(BINS as u32);
    let bands_text = number(bands);
    let groups = |width: u32| (ROWS * 2 * width).div_ceil(64);

    let power = network.tensor(both(BINS as u32));
    network.operation(Operation {
        label: "speech.power".into(),
        body: include_str!("shaders/power.wgsl"),
        constants: vec![
            ("BINS", bins.clone()),
            ("HOP", number(HOP)),
            ("WINDOW", number(WINDOW as u32)),
            ("SAMPLES", format!("{WINDOW_SAMPLES}i")),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("sound", Element::Float, sound),
            Binding::constant("window", Element::Float, window),
            Binding::constant("wave", Element::Float2, wave),
            Binding::writes("result", power),
        ],
        groups: groups(BINS as u32),
    });
    let levels = network.tensor(both(bands));
    network.operation(Operation {
        label: "speech.bands".into(),
        body: include_str!("shaders/bands.wgsl"),
        constants: vec![("BINS", bins), ("BANDS", bands_text.clone())],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("power", Element::Float, power),
            Binding::constant("filters", Element::Float, filters),
            Binding::writes("result", levels),
        ],
        groups: groups(bands),
    });
    let peak = network.tensor(Shape::flat(1));
    network.operation(Operation {
        label: "speech.peak".into(),
        body: include_str!("shaders/peak.wgsl"),
        constants: vec![("BANDS", bands_text.clone())],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("levels", Element::Float, levels),
            Binding::writes("result", peak),
        ],
        groups: 1,
    });
    let heard = network.tensor(both(bands));
    network.operation(Operation {
        label: "speech.level".into(),
        body: include_str!("shaders/level.wgsl"),
        constants: vec![("BANDS", bands_text)],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("levels", Element::Float, levels),
            Binding::reads("peak", Element::Float, peak),
            Binding::writes("result", heard),
        ],
        groups: groups(bands),
    });
    heard
}

/// Полосы слуха по Слейни: до 1 кГц ровные, выше расширяются вместе с частотой.
fn filters(bands: usize) -> Vec<f32> {
    const LINEAR_STEP: f64 = 200.0 / 3.0;
    const LINEAR_END: f64 = 1000.0;
    let growth = 6.4f64.ln() / 27.0;
    let linear_bands = LINEAR_END / LINEAR_STEP;
    let to_mel = |hertz: f64| {
        if hertz < LINEAR_END {
            hertz / LINEAR_STEP
        } else {
            linear_bands + (hertz / LINEAR_END).ln() / growth
        }
    };
    let to_hertz = |mel: f64| {
        if mel < linear_bands {
            mel * LINEAR_STEP
        } else {
            LINEAR_END * ((mel - linear_bands) * growth).exp()
        }
    };
    let top = to_mel(RATE / 2.0);
    let edges: Vec<f64> = (0..bands + 2)
        .map(|edge| to_hertz(top * edge as f64 / (bands + 1) as f64))
        .collect();
    edges
        .windows(3)
        .flat_map(|edges| {
            let [low, middle, high] = [edges[0], edges[1], edges[2]];
            (0..BINS).map(move |bin| {
                let hertz = bin as f64 * RATE / WINDOW as f64;
                let rising = (hertz - low) / (middle - low);
                let falling = (high - hertz) / (high - middle);
                // Широкая полоса собирает больше шума, поэтому делится на свою ширину.
                (rising.min(falling).max(0.0) * 2.0 / (high - low)) as f32
            })
        })
        .collect()
}
