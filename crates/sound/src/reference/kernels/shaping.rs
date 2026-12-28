//! Короткие обработки: хорус, насыщение, место в стереокартине и приглушение одного звука другим.
use super::{
    Work,
    tools::{approach, panned, quieted},
};
use crate::wave::{Phase, sine};

const COPIES: u32 = 3;
/// Треть оборота: копии качаются по очереди.
const THIRD: u32 = 0x5555_5555;

pub(super) fn chorus(work: &mut Work<'_>) {
    let [mut speed, mut depth, mut width, mut mix] = work.curves();
    let rate = work.orders.hertz as f32;
    let middle = (0.011 * rate) as i64;
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let (turning, reach) = (speed.phase(at).0, 0.0035 * rate * depth.value(at));
        let (width, mix) = (width.value(at), mix.value(at));
        for channel in 0..work.channels {
            let side = if channel % 2 == 1 { width } else { 0.0 };
            let mut wet = 0.0;
            for copy in 0..COPIES {
                // Каждый второй канал качается на четверть оборота позже соседа: звук расходится вширь.
                let turn = turning
                    .wrapping_add(THIRD.wrapping_mul(copy))
                    .wrapping_add((side * 1_073_741_824.0) as u32);
                let sway = sine(Phase(turn)) * reach;
                let whole = sway.floor();
                let place = frame as i64 - middle - whole as i64;
                let near = [1, 0, -1, -2].map(|step| work.input_at(0, place + step, channel));
                wet += between(near, sway - whole);
            }
            let dry = work.input(0, frame, channel);
            let sound = dry * (1.0 - mix) + wet * 0.577_350_3 * mix;
            work.told[frame * work.channels + channel] = sound;
        }
    }
}

/// Значение между вторым и третьим отсчётом по гладкой кривой через все четыре.
fn between(near: [f32; 4], part: f32) -> f32 {
    let [before, from, to, after] = near;
    let slope = (to - before) * 0.5;
    let bend = before - 2.5 * from + 2.0 * to - 0.5 * after;
    let twist = 0.5 * (after - before) + 1.5 * (from - to);
    from + part * (slope + part * (bend + part * twist))
}

/// Звук между отсчётами: веса соседей на расстоянии в полшага, полтора, два с половиной и три с половиной.
const BETWEEN: [f32; 4] = [0.626_592_6, -0.171_828_9, 0.067_296, -0.022_059_8];
/// Как из изогнутого звука, взятого вдвое чаще, выбрать каждый второй отсчёт: веса самого отсчёта и соседей по полшага.
/// Чуть приподнятый верх возвращает то, что съело усреднение.
const PICK: [f32; 5] = [
    0.624_853_6,
    0.293_052_5,
    -0.047_824_7,
    -0.126_762_7,
    0.069_108_1,
];
/// Точек вдвое более частого звука вокруг отсчёта: от пяти полушагов назад до четырёх вперёд.
const POINTS: usize = 10;

pub(super) fn saturate(work: &mut Work<'_>) {
    let [mut amount, mut mix, mut level] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let push = 8.0 * amount.value(at);
        let (mix, level) = (mix.value(at), level.value(at));
        for channel in 0..work.channels {
            let mut near = [0.0f32; POINTS];
            for (pair, place) in near
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(frame as i64 - 3..)
            {
                *pair = [
                    halfway(work, place, channel),
                    work.input_at(0, place + 1, channel),
                ];
            }
            let loud = bent(&near, push * push) * (1.0 + push * push).sqrt();
            let dry = work.input(0, frame, channel);
            work.told[frame * work.channels + channel] = (dry + (loud - dry) * mix) * level;
        }
    }
}

/// Звук посередине между отсчётом `frame` и следующим.
fn halfway(work: &Work<'_>, frame: i64, channel: usize) -> f32 {
    let mut sum = 0.0;
    for (weight, apart) in BETWEEN.iter().zip(0..) {
        let before = work.input_at(0, frame - apart, channel);
        sum += (before + work.input_at(0, frame + 1 + apart, channel)) * weight;
    }
    sum
}

/// Мягкий изгиб, усреднённый по пути от точки к точке: так новые гармоники не возвращаются из-за половины частоты
/// ложными нотами. Среднее берётся без деления на разность, поэтому точности хватает и на ровном звуке.
fn bent(near: &[f32; POINTS], push: f32) -> f32 {
    let bow = |sample: f32| (1.0 + push * sample * sample).sqrt();
    let mut shaped = 0.0;
    for (pair, point) in near.windows(2).zip(1usize..) {
        let along = (pair[0] + pair[1]) / (bow(pair[0]) + bow(pair[1]));
        shaped += along * PICK[point.abs_diff(5)];
    }
    shaped
}

pub(super) fn stereo(work: &mut Work<'_>) {
    let [mut pan, mut width] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let (pan, width) = (pan.value(at), width.value(at));
        for channel in 0..work.channels {
            let own = work.input(0, frame, channel);
            let place = frame * work.channels + channel;
            work.told[place] = if work.channels == 1 {
                own
            } else {
                let other = work.input(0, frame, 1 - channel);
                let middle = (own + other) * 0.5;
                let side = (own - other) * 0.5 * width;
                (middle + side) * panned(pan, channel, work.channels)
            };
        }
    }
}

pub(super) fn duck(work: &mut Work<'_>) {
    for channel in 0..work.channels {
        yielding(work, channel);
    }
}

fn yielding(work: &mut Work<'_>, channel: usize) {
    let [mut amount, mut sensitivity, mut attack, mut release] = work.curves();
    let rate = work.orders.hertz as f32;
    let mut pressed = work.memories[0].cell(0, channel);
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let mut key = 0.0f32;
        // Оба канала слушают ведущий звук целиком: иначе картина качалась бы из стороны в сторону.
        for other in 0..work.channels {
            key = key.max(work.input(1, frame, other).abs());
        }
        let wanted = (key * (1.0 + 15.0 * sensitivity.value(at))).min(1.0);
        let seconds = if wanted > pressed {
            attack.value(at)
        } else {
            release.value(at)
        };
        pressed = quieted(pressed + (wanted - pressed) * approach(seconds, rate));
        let sound = work.input(0, frame, channel) * (1.0 - amount.value(at) * pressed);
        work.told[frame * work.channels + channel] = sound;
    }
    work.memories[0].set_cell(0, channel, pressed);
}
