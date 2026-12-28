//! Реверберация: звук размывается четырьмя короткими кругами и расходится по восьми длинным задержкам, которые
//! перемешаны между собой без потерь. Каждый канал считает своё помещение, поэтому эхо широкое.
use super::{
    Work,
    tools::{approach, follow, nearer, quieted, slow_step},
};
use crate::wave::{Phase, fall, sine};

const LINES: usize = 8;
/// Длины задержек в секундах: у левого и правого каналов разные, и друг на друга они не делятся.
const LENGTHS: [[f32; LINES]; 2] = [
    [
        0.0437, 0.0522, 0.0605, 0.0683, 0.0767, 0.0858, 0.0961, 0.1063,
    ],
    [
        0.0459, 0.0541, 0.0589, 0.0701, 0.0749, 0.0887, 0.0937, 0.1091,
    ],
];
const BLURS: usize = 4;
const BLUR_LENGTHS: [[f32; BLURS]; 2] = [
    [0.004_77, 0.003_59, 0.012_73, 0.009_31],
    [0.005_03, 0.003_41, 0.011_89, 0.009_77],
];
const BLUR_SHARES: [f32; BLURS] = [0.75, 0.75, 0.625, 0.625];
/// Кто кому сколько отдаёт: строка — кому, столбец — кто. Энергия не теряется и не прибывает, а самой себе линия не
/// отдаёт ничего, поэтому на своей длине не звенит.
const EXCHANGE: [[f32; LINES]; LINES] = [
    [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
    [-1.0, 0.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0],
    [-1.0, -1.0, 0.0, 1.0, 1.0, -1.0, 1.0, -1.0],
    [-1.0, -1.0, -1.0, 0.0, 1.0, 1.0, -1.0, 1.0],
    [-1.0, 1.0, -1.0, -1.0, 0.0, 1.0, 1.0, -1.0],
    [-1.0, -1.0, 1.0, -1.0, -1.0, 0.0, 1.0, 1.0],
    [-1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 0.0, 1.0],
    [-1.0, 1.0, 1.0, -1.0, 1.0, -1.0, -1.0, 0.0],
];
/// Единица на корень из семи.
const EVEN: f32 = 0.377_964_47;
/// Линия памяти, где звук ждёт своего начала.
const WAITING: usize = LINES + BLURS;
/// Числа между отсчётами: яркость каждой линии, срез низа и размер.
const LOW: usize = LINES;
const SIZE: usize = LINES + 1;

pub(super) fn reverb(work: &mut Work<'_>) {
    for channel in 0..work.channels {
        ring(work, channel);
    }
}

fn ring(work: &mut Work<'_>, channel: usize) {
    let curves = work.curves();
    let [
        mut size,
        mut decay,
        mut delay,
        mut damping,
        mut low_cut,
        mut mix,
    ] = curves;
    let hertz = work.orders.hertz;
    let rate = hertz as f32;
    let room = channel % 2;
    // Соседа слышно только в стерео: в многоканальном звуке у каждого динамика своё помещение.
    let partner = if work.channels == 2 {
        channel ^ 1
    } else {
        channel
    };
    let mut dull: [f32; LINES] = std::array::from_fn(|line| work.memories[1].cell(line, channel));
    let mut low = work.memories[1].cell(LOW, channel);
    let mut spread = work.memories[1].cell(SIZE, channel);
    let settling = approach(0.6, rate);
    for frame in 0..work.orders.frames as usize {
        let (at, now) = (frame as i32, frame as i64);
        let moment = work.orders.moment(frame);
        // Размер меняется плавно: линии при этом подтягивают высоту, как лента, но не щёлкают.
        let wanted = 0.25 + 0.75 * size.value(at);
        spread = if spread == 0.0 {
            wanted
        } else {
            nearer(spread, wanted, settling, 1e-6)
        };
        let dry = work.input(0, frame, channel);
        let both = dry * 0.7 + work.input(0, frame, partner) * 0.3;
        low += (both - low) * follow(low_cut.value(at), rate);
        low = quieted(low);
        let tank = &mut work.memories[0];
        tank.set(now, WAITING, channel, both - low);
        let back = (delay.value(at) * rate).round_ties_even() as i64;
        let mut fresh = tank.at(now - back, WAITING, channel);
        for blur in 0..BLURS {
            let back = (BLUR_LENGTHS[room][blur] * rate) as i64;
            let past = tank.at(now - back, LINES + blur, channel);
            let kept = quieted(fresh + past * BLUR_SHARES[blur]);
            tank.set(now, LINES + blur, channel, kept);
            fresh = past - kept * BLUR_SHARES[blur];
        }
        let bright = follow(16_000.0 * fall(2.5 * damping.value(at)), rate);
        let seconds = decay.value(at);
        let mut heard = [0.0f32; LINES];
        let mut mixed = [0.0f32; LINES];
        for line in 0..LINES {
            let length = LENGTHS[room][line] * spread;
            // Длина каждой линии чуть гуляет: иначе эхо звенело бы на собственных нотах.
            let pace = 0.09 + 0.06 * line as f32;
            let slow = slow_step(pace, hertz).wrapping_mul(moment);
            let sway = sine(Phase(
                slow.wrapping_add((line as u32).wrapping_mul(0x2f5a_1d37)),
            ));
            let back = length * rate + 0.000_6 * rate * sway;
            let whole = back.floor();
            let part = back - whole;
            let near = tank.at(now - whole as i64, line, channel);
            let far = tank.at(now - whole as i64 - 1, line, channel);
            heard[line] = near + (far - near) * part;
            dull[line] = quieted(dull[line] + (heard[line] - dull[line]) * bright);
            mixed[line] = dull[line] * fall(6.907_755 * length / seconds);
        }
        let mut tail = 0.0;
        for (line, shares) in EXCHANGE.iter().enumerate() {
            let half = |at: usize| {
                (at..at + 4)
                    .map(|from| shares[from] * mixed[from])
                    .sum::<f32>()
            };
            let returned = half(0) + half(4);
            let entering = fresh * if line % 2 == 0 { 0.5 } else { -0.5 };
            tank.set(now, line, channel, quieted(entering + returned * EVEN));
            tail += heard[line] * if line % 4 < 2 { 1.0 } else { -1.0 };
        }
        // Долгое эхо копит больше звука: громкость выравнивается, чтобы ручка меняла длину, а не силу.
        let kept = fall(6.907_755 * 0.0738 * spread / seconds);
        let wet = fresh * 0.35 + tail * (1.0 - kept * kept).sqrt() * 0.9;
        let share = mix.value(at);
        work.told[frame * work.channels + channel] = dry * (1.0 - share) + wet * share;
    }
    let cells = &mut work.memories[1];
    for (line, value) in dull.iter().enumerate() {
        cells.set_cell(line, channel, *value);
    }
    cells.set_cell(LOW, channel, low);
    cells.set_cell(SIZE, channel, spread);
}
