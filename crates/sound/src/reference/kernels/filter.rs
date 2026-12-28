//! Фильтр: низ, верх или полоса.
use super::{
    Work,
    tools::{Swing, approach, slope},
};
use crate::wave::fall;

/// Два накопителя, веса трёх видов и отметка, что веса уже выставлены.
const SWING: usize = 0;
const WEIGHTS: usize = 2;
const IS_SET: usize = 5;

pub(super) fn filter(work: &mut Work<'_>) {
    for channel in 0..work.channels {
        pass(work, channel);
    }
}

fn pass(work: &mut Work<'_>, channel: usize) {
    let [mut kind, mut cutoff, mut resonance] = work.curves();
    let rate = work.orders.hertz as f32;
    let cells = &work.memories[0];
    let mut swing = Swing {
        first: cells.cell(SWING, channel),
        second: cells.cell(SWING + 1, channel),
    };
    let mut weights: [f32; 3] = std::array::from_fn(|at| cells.cell(WEIGHTS + at, channel));
    let mut is_set = cells.cell(IS_SET, channel) > 0.0;
    let share = approach(0.02, rate);
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let wanted = kind.value(at) as usize;
        for (number, weight) in weights.iter_mut().enumerate() {
            let target = if number == wanted { 1.0 } else { 0.0 };
            // Вид меняется не скачком, а за сотые доли секунды.
            *weight = if is_set {
                *weight + (target - *weight) * share
            } else {
                target
            };
        }
        is_set = true;
        let hertz = cutoff.value(at);
        // На самом низу звон резонанса длился бы секунды: там он прижат.
        let damping =
            (std::f32::consts::SQRT_2 * fall(2.65 * resonance.value(at))).max(5.9 / hertz);
        let bands = swing.pass(work.input(0, frame, channel), slope(hertz, rate), damping);
        // Резонанс поднимает свою частоту, а остальной звук настолько же отступает.
        let even = (damping * std::f32::consts::FRAC_1_SQRT_2).min(1.0).sqrt();
        let sound =
            (bands.low * weights[0] + bands.high * weights[1]) * even + bands.band * weights[2];
        work.told[frame * work.channels + channel] = sound;
    }
    let cells = &mut work.memories[0];
    cells.set_cell(SWING, channel, swing.first);
    cells.set_cell(SWING + 1, channel, swing.second);
    for (at, weight) in weights.iter().enumerate() {
        cells.set_cell(WEIGHTS + at, channel, *weight);
    }
    cells.set_cell(IS_SET, channel, 1.0);
}
