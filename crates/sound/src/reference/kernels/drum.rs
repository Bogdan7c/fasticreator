//! Барабан: тон, у которого падает высота, и щепотка шума. Из него же выходят том, хлопок и тарелочка.
use super::{
    Work,
    tools::{eased, panned, turned},
};
use crate::wave::{Phase, fall, noise, sine};

#[derive(Clone, Copy)]
struct Panel {
    hiss: f32,
    brightness: f32,
    width: f32,
    rate: f32,
    seed: u32,
    channels: usize,
}

/// Один удар, откуда бы он ни пришёл: из нот или от столкновения.
#[derive(Clone, Copy)]
struct Blow {
    age: u32,
    phase: Phase,
    hertz: f32,
    drop: f32,
    decay: f32,
    pan: f32,
    seed: u32,
    strength: f32,
}

pub(super) fn drum(work: &mut Work<'_>) {
    // Первые три ручки удар запоминает сам.
    let [_, _, _, mut level, mut hiss, mut brightness, mut width] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let panel = Panel {
            hiss: hiss.value(at),
            brightness: brightness.value(at),
            width: width.value(at),
            rate: work.orders.hertz as f32,
            seed: work.orders.seed,
            channels: work.channels,
        };
        let mut sum = [0.0; 2];
        let mut beat = |blow: &Blow| {
            for (channel, side) in sum.iter_mut().enumerate() {
                *side += beaten(blow, channel, &panel);
            }
        };
        for (hit, words) in work.hits() {
            if let Some(age) = hit.age(at) {
                beat(&Blow {
                    age,
                    phase: words.phase(0, age),
                    hertz: words.number(0),
                    drop: words.number(2),
                    decay: words.number(3),
                    pan: 0.0,
                    seed: hit.seed,
                    strength: hit.strength * hit.fade(at),
                });
            }
        }
        for (note, words) in work.notes() {
            if let Some(age) = note.age(at) {
                beat(&Blow {
                    age,
                    phase: note.course.phase(age, 1.0),
                    hertz: note.course.hertz(age, panel.rate),
                    drop: words.number(0),
                    decay: words.number(1),
                    pan: words.number(2),
                    seed: note.seed,
                    strength: note.strength * note.fade(at),
                });
            }
        }
        let level = level.value(at);
        work.put_sides(frame, sum.map(|side| side * level));
    }
}

fn beaten(blow: &Blow, channel: usize, panel: &Panel) -> f32 {
    let seconds = blow.age as f32 / panel.rate;
    let pace = (0.035f32).min(3.0 / blow.hertz);
    let bend = 6.0 * blow.drop * blow.hertz * pace * (1.0 - fall(seconds / pace));
    let phase = blow.phase.0.wrapping_add(turned(bend).0);
    let gone = (seconds / blow.decay).min(1.0);
    let left = (1.0 - gone) * (1.0 - gone);
    let body = sine(Phase(phase)) + 0.3 * sine(Phase(phase.wrapping_mul(2))) * fall(seconds / 0.05);
    let tone = body * left * fall(4.0 * gone);
    // Шум у каждого канала наполовину свой: настолько он и широк.
    let grain = |back: u32| {
        let place = blow.age.wrapping_sub(back);
        let shared = noise(panel.seed ^ blow.seed, place);
        let own = noise(
            panel.seed ^ blow.seed ^ (0x5bd1_e995 + channel as u32),
            place,
        );
        shared + (own - shared) * 0.5 * panel.width
    };
    let (now, before, earlier) = (grain(0), grain(1), grain(2));
    let dark = (now + before + earlier) * 0.5;
    let bright = (now - 2.0 * before + earlier) * 0.45;
    let color = dark + (bright - dark) * panel.brightness;
    let hiss = color * left * fall(7.0 * gone);
    let click = color * fall(seconds / 0.003) * 0.35 * panel.brightness;
    let sound = tone * (1.0 - panel.hiss) + hiss * panel.hiss + click;
    let quick = eased(seconds / 0.0006);
    sound * quick * 0.7 * blow.strength * panned(blow.pan, channel, panel.channels)
}
