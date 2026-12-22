//! Звук в спектр и обратно, признаки для сети и применение её ответа. Числа повторяют
//! подготовку, на которой сеть училась: менять их нельзя.
use crate::network::{
    Beginning, Binding, ConstantId, Element, NetworkBuilder, Operation, Shape, TensorId,
};
use std::f64::consts::PI;

/// Отсчётов в одном ряду: 10 мс.
pub(super) const HOP: usize = 480;
/// Отсчётов в окне спектра: ряд и предыдущий.
const WINDOW: usize = 2 * HOP;
/// Частот в спектре.
pub(super) const BINS: u32 = 481;
/// Полос слуха, для которых сеть решает громкость.
pub(super) const BANDS: usize = 32;
/// Нижних частот, которые сеть восстанавливает точно, вместе с фазой.
pub(super) const DEEP_BINS: u32 = 96;
/// Из скольких соседних рядов собирается каждая точно восстановленная частота.
pub(super) const TAPS: u32 = 5;
/// На сколько рядов вперёд сеть заглядывает, прежде чем ответить.
const LOOKAHEAD: u32 = 2;
/// Задержка ответа: взгляд вперёд и ещё ряд, потому что окна накладываются.
pub(super) const DELAY: usize = (LOOKAHEAD as usize + 1) * HOP;
/// Насколько медленно привыкает нормализация признаков.
const MEMORY: f32 = 0.99;
/// Тише этого привычная громкость частоты не считается. Слышимый звук на порядки громче.
const QUIETEST: f32 = 1e-10;
/// Привычная громкость до начала звука, в децибелах: от нижней полосы к верхней.
const FIRST_LEVELS: [f32; 2] = [-60.0, -90.0];
/// То же для точно восстанавливаемых частот, разами.
const FIRST_AMPLITUDES: [f32; 2] = [0.001, 0.0001];

/// Таблицы, общие для перевода в спектр и обратно.
#[derive(Clone, Copy)]
pub(super) struct Tables {
    window: ConstantId,
    waves: ConstantId,
}

impl Tables {
    pub(super) fn new(network: &mut NetworkBuilder<'_>) -> Self {
        let window: Vec<f32> = (0..WINDOW)
            .map(|index| {
                let slope = (0.5 * PI * (index as f64 + 0.5) / HOP as f64).sin();
                (0.5 * PI * slope * slope).sin() as f32
            })
            .collect();
        let waves: Vec<[f32; 2]> = (0..WINDOW)
            .map(|index| {
                let angle = 2.0 * PI * index as f64 / WINDOW as f64;
                [angle.cos() as f32, angle.sin() as f32]
            })
            .collect();
        Self {
            window: network.table(&window),
            waves: network.table(&waves),
        }
    }
}

/// Ровный переход между двумя значениями.
fn slope([from, to]: [f32; 2], count: usize) -> Vec<f32> {
    let step = (to - from) / (count - 1) as f32;
    (0..count).map(|index| from + index as f32 * step).collect()
}

/// Сколько частот спектра в каждой полосе слуха: внизу по две, вверху десятки.
fn band_sizes() -> [usize; BANDS] {
    /// Уже двух частот полоса не бывает.
    const NARROWEST: i64 = 2;
    let to_erb = |hertz: f64| 9.265 * (1.0 + hertz / (24.7 * 9.265)).ln();
    let to_hertz = |erb: f64| 24.7 * 9.265 * ((erb / 9.265).exp() - 1.0);
    let step = to_erb(f64::from(super::RATE) / 2.0) / BANDS as f64;
    let bin = f64::from(super::RATE) / WINDOW as f64;
    let (mut previous, mut borrowed) = (0, 0);
    let mut sizes = [0; BANDS];
    for (index, size) in sizes.iter_mut().enumerate() {
        let edge = (to_hertz((index + 1) as f64 * step) / bin).round() as i64;
        let wanted = edge - previous - borrowed;
        // Чего полосе не хватило до двух частот, она занимает у следующей.
        borrowed = (NARROWEST - wanted).max(0);
        *size = wanted.max(NARROWEST) as usize;
        previous = edge;
    }
    // Последняя полоса забирает остаток, чтобы вместе вышел весь спектр.
    let others: usize = sizes[..BANDS - 1].iter().sum();
    sizes[BANDS - 1] = BINS as usize - others;
    sizes
}

fn number(value: u32) -> String {
    format!("{value}u")
}

/// Сколько групп по 64 нужно на столько чисел.
fn groups(count: u32) -> u32 {
    count.div_ceil(64)
}

/// Звук → спектр. Ряд спектра видит ряд звука и предыдущий.
pub(super) fn analyse(
    network: &mut NetworkBuilder<'_>,
    tables: Tables,
    sound: TensorId,
) -> TensorId {
    network.remember(sound, 1);
    let spectrum = network.tensor(Shape {
        places: BINS,
        channels: 2,
    });
    // Ответ сети на ряд собирается из соседей с обеих сторон.
    network.remember(spectrum, LOOKAHEAD + TAPS / 2);
    let count = network.steps() * BINS;
    network.operation(Operation {
        label: "spectrum".into(),
        body: include_str!("shaders/analyse.wgsl"),
        constants: transform_constants(count),
        helpers: String::new(),
        bindings: vec![
            Binding::reads("sound", Element::Float, sound),
            Binding::constant("window", Element::Float, tables.window),
            Binding::constant("waves", Element::Float2, tables.waves),
            Binding::writes("spectrum", spectrum),
        ],
        groups: groups(count),
    });
    spectrum
}

fn transform_constants(count: u32) -> Vec<(&'static str, String)> {
    vec![
        ("HOP", number(HOP as u32)),
        ("WINDOW", number(WINDOW as u32)),
        ("BINS", number(BINS)),
        ("COUNT", number(count)),
    ]
}

/// Громкость полос относительно привычной.
pub(super) fn band_levels(network: &mut NetworkBuilder<'_>, spectrum: TensorId) -> TensorId {
    let mut edge = 0;
    let edges: Vec<u32> = std::iter::once(0)
        .chain(band_sizes().map(|size| {
            edge += size as u32;
            edge
        }))
        .collect();
    let edges = network.table(&edges);
    let usual = network.state(Beginning::Numbers(slope(FIRST_LEVELS, BANDS)));
    let levels = network.tensor(Shape {
        places: BANDS as u32,
        channels: 1,
    });
    network.operation(Operation {
        label: "band levels".into(),
        body: include_str!("shaders/band_levels.wgsl"),
        constants: vec![
            ("BINS", number(BINS)),
            ("BANDS", number(BANDS as u32)),
            ("MEMORY", format!("{MEMORY:?}f")),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("spectrum", Element::Float2, spectrum),
            Binding::constant("edges", Element::Uint, edges),
            Binding::state("usual", Element::Float, usual),
            Binding::writes("levels", levels),
        ],
        groups: 1,
    });
    levels
}

/// Нижние частоты, выровненные по привычной громкости.
pub(super) fn deep_bins(network: &mut NetworkBuilder<'_>, spectrum: TensorId) -> TensorId {
    let usual = network.state(Beginning::Numbers(slope(
        FIRST_AMPLITUDES,
        DEEP_BINS as usize,
    )));
    let deep = network.tensor(Shape {
        places: DEEP_BINS,
        channels: 2,
    });
    network.operation(Operation {
        label: "deep bins".into(),
        body: include_str!("shaders/deep_bins.wgsl"),
        constants: vec![
            ("BINS", number(BINS)),
            ("DEEP_BINS", number(DEEP_BINS)),
            ("MEMORY", format!("{MEMORY:?}f")),
            ("QUIETEST", format!("{QUIETEST:?}f")),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("spectrum", Element::Float2, spectrum),
            Binding::state("usual", Element::Float, usual),
            Binding::writes("deep", deep),
        ],
        groups: 1,
    });
    deep
}

/// Применяет ответ сети: громкость полос вверху, точное восстановление внизу.
pub(super) fn enhance(
    network: &mut NetworkBuilder<'_>,
    spectrum: TensorId,
    mask: TensorId,
    taps: TensorId,
) -> TensorId {
    let bands: Vec<u32> = (0u32..)
        .zip(band_sizes())
        .flat_map(|(band, size)| std::iter::repeat_n(band, size))
        .collect();
    let bands = network.table(&bands);
    let clean = network.tensor(Shape {
        places: BINS,
        channels: 2,
    });
    let count = network.steps() * BINS;
    network.operation(Operation {
        label: "enhance".into(),
        body: include_str!("shaders/enhance.wgsl"),
        constants: vec![
            ("BINS", number(BINS)),
            ("BANDS", number(BANDS as u32)),
            ("DEEP_BINS", number(DEEP_BINS)),
            ("TAPS", number(TAPS)),
            ("LOOKAHEAD", number(LOOKAHEAD)),
            ("COUNT", number(count)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("spectrum", Element::Float2, spectrum),
            Binding::reads("mask", Element::Float, mask),
            Binding::reads("taps", Element::Float2, taps),
            Binding::constant("bands", Element::Uint, bands),
            Binding::writes("clean", clean),
        ],
        groups: groups(count),
    });
    clean
}

/// Спектр → звук. Ряд звука складывается из двух соседних окон.
pub(super) fn synthesise(
    network: &mut NetworkBuilder<'_>,
    tables: Tables,
    spectrum: TensorId,
) -> TensorId {
    network.remember(spectrum, 1);
    let sound = network.tensor(Shape::flat(HOP as u32));
    let count = network.steps() * HOP as u32;
    network.operation(Operation {
        label: "sound".into(),
        body: include_str!("shaders/synthesise.wgsl"),
        constants: transform_constants(count),
        helpers: String::new(),
        bindings: vec![
            Binding::reads("spectrum", Element::Float2, spectrum),
            Binding::constant("window", Element::Float, tables.window),
            Binding::constant("waves", Element::Float2, tables.waves),
            Binding::writes("sound", sound),
        ],
        groups: groups(count),
    });
    sound
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Полосы обязаны совпасть с теми, на которых училась сеть.
    #[test]
    fn bands_match_the_training_ones() {
        assert_eq!(
            band_sizes(),
            [
                2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 5, 5, 7, 7, 8, 10, 12, 13, 15, 18, 20, 24,
                28, 31, 37, 42, 50, 56, 67
            ]
        );
    }
}
