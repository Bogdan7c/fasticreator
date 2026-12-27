//! Большой удар: низ, который проседает, облако шума, которое темнеет, и осыпь из отдельных осколков.
use super::{
    Work,
    tools::{chance, eased, panned, turned},
};
use crate::wave::{Phase, fall, noise, sine};

/// Осколков в одном ударе.
const SPLINTERS: u32 = 40;
/// Полосы шума: сколько раз в секунду он меняется, сколько в нём силы и какую долю удара он звучит.
const CLOUD: [(u32, f32, f32); 6] = [
    (180, 1.0, 0.6),
    (420, 0.9, 0.45),
    (980, 0.8, 0.32),
    (2300, 0.7, 0.22),
    (5400, 0.6, 0.14),
    (11_000, 0.5, 0.08),
];

#[derive(Clone, Copy)]
struct Panel {
    rumble: f32,
    debris: f32,
    brightness: f32,
    width: f32,
    rate: f32,
    hertz: u32,
    seed: u32,
    channels: usize,
}

#[derive(Clone, Copy)]
struct Blow {
    age: u32,
    phase: Phase,
    hertz: f32,
    decay: f32,
    pan: f32,
    seed: u32,
    strength: f32,
}

pub(super) fn impact(work: &mut Work<'_>) {
    let [
        _,
        _,
        mut level,
        mut rumble,
        mut debris,
        mut brightness,
        mut width,
    ] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let panel = Panel {
            rumble: rumble.value(at),
            debris: debris.value(at),
            brightness: brightness.value(at),
            width: width.value(at),
            rate: work.orders.hertz as f32,
            hertz: work.orders.hertz,
            seed: work.orders.seed,
            channels: work.channels,
        };
        let mut sum = [0.0; 2];
        let mut strike = |blow: &Blow| {
            let own = crashed(blow, &panel);
            sum = [sum[0] + own[0], sum[1] + own[1]];
        };
        for (hit, words) in work.hits() {
            if let Some(age) = hit.age(at) {
                strike(&Blow {
                    age,
                    phase: words.phase(0, age),
                    hertz: words.number(0),
                    decay: words.number(2),
                    pan: 0.0,
                    seed: hit.seed,
                    strength: hit.strength * hit.fade(at),
                });
            }
        }
        for (note, words) in work.notes() {
            if let Some(age) = note.age(at) {
                strike(&Blow {
                    age,
                    phase: note.course.phase(age, 1.0),
                    hertz: note.course.hertz(age, panel.rate),
                    decay: words.number(0),
                    pan: words.number(1),
                    seed: note.seed,
                    strength: note.strength * note.fade(at),
                });
            }
        }
        let level = level.value(at);
        work.put_sides(frame, sum.map(|side| side * level));
    }
}

/// Удар слева и справа: низ у них общий, облако и осыпь — у каждого канала свои.
fn crashed(blow: &Blow, panel: &Panel) -> [f32; 2] {
    let seconds = blow.age as f32 / panel.rate;
    let gone = (seconds / blow.decay).min(1.0);
    let left = (1.0 - gone) * (1.0 - gone);
    let pace = (0.09f32).min(5.0 / blow.hertz);
    let bend = 2.5 * blow.hertz * pace * (1.0 - fall(seconds / pace));
    let phase = blow.phase.0.wrapping_add(turned(bend).0);
    let low = sine(Phase(phase))
        + 0.7 * sine(Phase(phase.wrapping_mul(2))) * fall(seconds / 0.6)
        + 0.45 * sine(Phase(phase.wrapping_mul(3))) * fall(seconds / 0.35);
    let boom = low * left * fall(3.5 * gone);
    let cloud = clouds(blow, gone, panel);
    let mut dust = [0.0f32; 2];
    for number in 0..SPLINTERS {
        if let Some((ring, spot)) = splinter(blow, number, panel) {
            for (channel, side) in dust.iter_mut().enumerate() {
                *side += ring * panned(spot, channel, panel.channels);
            }
        }
    }
    let quick = eased(seconds / 0.002);
    [0, 1].map(|channel| {
        let sound = boom * 0.6
            + (cloud[channel] * left * panel.rumble + dust[channel] * 0.5 * panel.debris);
        sound * quick * blow.strength * panned(blow.pan, channel, panel.channels) * 0.7
    })
}

/// Облако шума: чем дальше от удара, тем меньше в нём верхних полос.
fn clouds(blow: &Blow, gone: f32, panel: &Panel) -> [f32; 2] {
    let own = panel.seed ^ blow.seed;
    let mut clouds = [0.0f32; 2];
    for (number, (speed, share, length)) in (0u32..).zip(CLOUD) {
        let salt = own ^ (number * 2 + 2);
        let shared = rustle(salt, blow.age, panel.hertz, speed);
        let tilt = fall(number as f32 * 0.7 * (1.0 - panel.brightness));
        let faded = fall(6.0 * gone / length);
        for (channel, cloud) in (0u32..).zip(&mut clouds) {
            let salt = salt ^ (0x5bd1_e995 + channel);
            let apart = rustle(salt, blow.age, panel.hertz, speed);
            let mixed = shared + (apart - shared) * 0.7 * panel.width;
            *cloud += mixed * share * tilt * faded;
        }
    }
    clouds
}

/// Шум, который меняется `speed` раз в секунду и плавно идёт от числа к числу. Соседние числа вычтены друг из друга,
/// поэтому постоянной составляющей в нём нет.
fn rustle(salt: u32, age: u32, hertz: u32, speed: u32) -> f32 {
    let length = (hertz / speed).max(1);
    let (place, inside) = (age / length, age % length);
    let share = eased(inside as f32 / length as f32);
    let [first, second, third] = [0, 1, 2].map(|next| noise(salt, place.wrapping_add(next)));
    let (from, to) = (second - first, third - second);
    from + (to - from) * share
}

/// Один осколок: короткий звон в свой миг, на своей высоте и в своём месте; `None` — сейчас он молчит. Всё в целых
/// числах: на долю отсчёта сдвинутый осколок звучал бы у видеокарты и процессора по-разному.
fn splinter(blow: &Blow, number: u32, panel: &Panel) -> Option<(f32, f32)> {
    let (hertz, age) = (panel.hertz, blow.age);
    let salt = panel.seed ^ blow.seed ^ (0x1000 + number * 8);
    let lot = |part: u32| (chance(salt, part) * 65_536.0) as u32;
    let moment = lot(0);
    // Сначала сыплется густо, потом всё реже.
    let sooner = (moment * moment) >> 16;
    let span = (blow.decay * panel.rate * 0.6) as u32;
    let falls_at = (((span >> 4) * (sooner >> 4)) >> 8) + hertz / 50;
    // В каждый миг звенят один-два осколка из сорока: остальным хватает одной проверки.
    if age < falls_at || age >= falls_at + hertz / 100 + hertz / 12 {
        return None;
    }
    let lasts = hertz / 100 + ((hertz / 12) >> 4) * (lot(2) >> 4) / 4096 * 16;
    if age >= falls_at + lasts {
        return None;
    }
    let age = age - falls_at;
    let pitch = (900 + ((5200 * (lot(1) >> 4)) >> 12)).min(hertz / 4);
    let step = ((pitch * 65_536) / hertz) << 16;
    let gone = age as f32 / lasts as f32;
    let wave =
        sine(Phase(step.wrapping_mul(age))) + 0.5 * sine(Phase((step / 5 * 8).wrapping_mul(age)));
    let quick = eased(age as f32 / (0.001 * panel.rate));
    let ring = wave * (1.0 - gone) * (1.0 - gone) * fall(4.0 * gone) * quick;
    let quieter = 1.0 - 0.8 * moment as f32 / 65_536.0;
    let force = chance(salt, 3);
    Some((ring * quieter * force * force, noise(salt, 4) * panel.width))
}
