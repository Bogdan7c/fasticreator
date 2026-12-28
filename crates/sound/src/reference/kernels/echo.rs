//! Эхо: повторы по очереди слева и справа, каждый тише и глуше прошлого.
use super::{
    Work,
    tools::{approach, follow, nearer, quieted},
};
use crate::wave::fall;

/// Числа между отсчётами: глухота каждой стороны и длина, на которой сейчас стоит задержка.
const BACK: usize = 2;

pub(super) fn echo(work: &mut Work<'_>) {
    for channel in 0..work.channels {
        repeat(work, channel);
    }
}

/// Каждый канал считает обе стороны целиком: соседний канал считается рядом с ним, и подсмотреть его память нельзя.
fn repeat(work: &mut Work<'_>, channel: usize) {
    let curves = work.curves();
    let [mut time, mut feedback, mut damping, mut width, mut mix] = curves;
    let rate = work.orders.hertz as f32;
    // Из стороны в сторону эхо ходит только в стерео. В моно и в многоканальном звуке каждый канал повторяет себя.
    let is_stereo = work.channels == 2;
    let [left, right] = if is_stereo { [0, 1] } else { [channel; 2] };
    let own = if is_stereo { channel } else { 0 };
    let mut dull: [f32; 2] = std::array::from_fn(|side| work.memories[1].cell(side, channel));
    let mut back = work.memories[1].cell(BACK, channel);
    let gliding = approach(0.4, rate);
    for frame in 0..work.orders.frames as usize {
        let (at, now) = (frame as i32, frame as i64);
        let wanted = (time.value(at) * rate).round_ties_even().max(1.0);
        // Новая длина набирается плавно, как у ленты, которую подкручивают.
        back = if back == 0.0 {
            wanted
        } else {
            nearer(back, wanted, gliding, 0.02 + wanted * 2e-7)
        };
        let whole = back.floor();
        let part = back - whole;
        let across = if is_stereo { width.value(at) } else { 0.0 };
        let (share, bright) = (
            feedback.value(at),
            follow(18_000.0 * fall(3.0 * damping.value(at)), rate),
        );
        let inputs = [work.input(0, frame, left), work.input(0, frame, right)];
        let line = &mut work.memories[0];
        let mut heard = [0.0f32; 2];
        for side in 0..2 {
            let near = line.at(now - whole as i64, side, channel);
            let far = line.at(now - whole as i64 - 1, side, channel);
            let past = near + (far - near) * part;
            dull[side] = quieted(dull[side] + (past - dull[side]) * bright);
            heard[side] = dull[side];
        }
        let middle = (inputs[0] + inputs[1]) * std::f32::consts::FRAC_1_SQRT_2;
        let entering = [
            inputs[0] + (middle - inputs[0]) * across,
            inputs[1] * (1.0 - across),
        ];
        for side in 0..2 {
            let returned = heard[side] + (heard[1 - side] - heard[side]) * across;
            line.set(
                now,
                side,
                channel,
                quieted(entering[side] + returned * share),
            );
        }
        let (dry, mix) = (work.input(0, frame, channel), mix.value(at));
        work.told[frame * work.channels + channel] = dry * (1.0 - mix) + heard[own] * mix;
    }
    let cells = &mut work.memories[1];
    for (side, value) in dull.iter().enumerate() {
        cells.set_cell(side, channel, *value);
    }
    cells.set_cell(BACK, channel, back);
}
