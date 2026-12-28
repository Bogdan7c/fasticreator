//! Ветер: шум, который проходит через две подвижные полосы и низкий гул. Силу порыва ведёт ручка, а сам он ещё и
//! гуляет понемногу.
use super::{
    Work,
    tools::{Swing, eased, follow, quieted, slope},
};
use crate::wave::{fall, noise};

/// Три фильтра по два накопителя, а за ними — притупленный шум.
const SWINGS: usize = 3;
const DULL: usize = 2 * SWINGS;

pub(super) fn wind(work: &mut Work<'_>) {
    for channel in 0..work.channels {
        blow(work, channel);
    }
}

fn blow(work: &mut Work<'_>, channel: usize) {
    let curves = work.curves();
    let [
        mut level,
        mut gust,
        mut wander,
        mut brightness,
        mut howl,
        mut width,
    ] = curves;
    let (hertz, seed) = (work.orders.hertz, work.orders.seed);
    let rate = hertz as f32;
    let own_seed = seed ^ (0x5bd1_e995 + channel as u32);
    let mut swings: [Swing; SWINGS] = std::array::from_fn(|number| Swing {
        first: work.memories[0].cell(2 * number, channel),
        second: work.memories[0].cell(2 * number + 1, channel),
    });
    let mut dull = work.memories[0].cell(DULL, channel);
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let moment = work.orders.moment(frame);
        let (width, wander) = (width.value(at), wander.value(at));
        let mixed = |salt: u32, length: u32| {
            let shared = drift(seed ^ salt, moment, length);
            shared + (drift(own_seed ^ salt, moment, length) - shared) * 0.5 * width
        };
        let slow = mixed(1, hertz * 3 / 2);
        let quick = mixed(2, hertz * 2 / 5);
        let force = gust.value(at) * (1.0 + wander * (0.6 * slow + 0.35 * quick));
        let shared = noise(seed, moment);
        let hiss = shared + (noise(own_seed, moment) - shared) * width * 0.8;
        // Сильный ветер звучит выше и ярче слабого.
        let center = (150.0 + 750.0 * force) * (0.6 + 0.8 * brightness.value(at));
        let damping = 1.4 * fall(2.6 * howl.value(at));
        // Ветер мягче белого шума: чем дальше от его середины, тем меньше верха.
        dull = quieted(dull + (hiss - dull) * follow(center * 2.5, rate));
        let whistle = swings[0].pass(dull, slope(center, rate), damping).band;
        let edge = swings[1]
            .pass(dull, slope(center * 2.6, rate), damping * 1.3)
            .band;
        let hum = swings[2].pass(hiss, slope(90.0, rate), 1.2).band;
        // Узкая полоса пропускает меньше шума: громкость от воя не падает.
        let narrow = 1.0 / damping.sqrt();
        let body = (whistle * 1.9 + edge * (0.4 + force)) * narrow + hum * 1.2;
        let sound = body * force * force.sqrt() * level.value(at);
        work.told[frame * work.channels + channel] = sound;
    }
    for (number, swing) in swings.iter().enumerate() {
        work.memories[0].set_cell(2 * number, channel, swing.first);
        work.memories[0].set_cell(2 * number + 1, channel, swing.second);
    }
    work.memories[0].set_cell(DULL, channel, dull);
}

/// Случайная величина от −1 до 1, которая плавно идёт от числа к числу, по `length` отсчётов на каждое.
fn drift(salt: u32, moment: u32, length: u32) -> f32 {
    let (place, inside) = (moment / length, moment % length);
    let from = noise(salt, place);
    from + (noise(salt, place.wrapping_add(1)) - from) * eased(inside as f32 / length as f32)
}
