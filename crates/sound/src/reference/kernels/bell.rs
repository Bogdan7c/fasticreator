//! Колокольчик и капля: несколько тонов, каждый стихает со своей скоростью.
use super::{
    Carried, Work,
    tools::{eased, panned, turned},
};
use crate::{
    score::SoundingNote,
    wave::{Phase, fall, noise, sine},
};

/// Во сколько раз каждый тон выше самой ноты: у струны и у металла.
const SOFT: [f32; 8] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];
const METAL: [f32; 8] = [1.0, 2.0, 2.76, 4.1, 5.4, 6.9, 8.93, 11.0];

#[derive(Clone, Copy)]
struct Panel {
    brightness: f32,
    width: f32,
    rate: f32,
    seed: u32,
    channels: usize,
}

pub(super) fn bell(work: &mut Work<'_>) {
    let [mut level, mut brightness, mut width] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let panel = Panel {
            brightness: brightness.value(at),
            width: width.value(at),
            rate: work.orders.hertz as f32,
            seed: work.orders.seed,
            channels: work.channels,
        };
        let mut sum = [0.0; 2];
        for (note, words) in work.notes() {
            if let Some(age) = note.age(at) {
                for (channel, side) in sum.iter_mut().enumerate() {
                    *side += struck(note, words, (age, at), channel, &panel);
                }
            }
        }
        let level = level.value(at);
        work.put_sides(frame, sum.map(|side| side * level));
    }
}

fn struck(
    note: &SoundingNote,
    words: Carried<'_>,
    (age, at): (u32, i32),
    channel: usize,
    panel: &Panel,
) -> f32 {
    let [decay, metal, drop, pan] = [0, 1, 2, 3].map(|place| words.number(place));
    let seconds = age as f32 / panel.rate;
    let pitch = note.course.hertz(age, panel.rate);
    let bright = panel.brightness * (0.5 + 0.5 * note.strength.clamp(0.0, 1.0));
    // Капля: высота подъезжает снизу. Оборотов при этом набирается немного, и точности `f32` на них хватает.
    let pace = (0.03f32).min(8.0 / pitch);
    let climb = -0.6 * drop * pitch * pace * (1.0 - fall(seconds / pace));
    let side = if channel == 0 { -1.0 } else { 1.0 };
    let mut sum = 0.0;
    for (number, (soft, metallic)) in SOFT.iter().zip(METAL).enumerate() {
        let step = number as f32;
        let gone = seconds * (1.0 + 0.55 * step) / decay;
        // Каждый следующий тон смолкает раньше: дальше считать нечего.
        if gone >= 1.0 {
            break;
        }
        let ratio = soft + (metallic - soft) * metal;
        let above = pitch * ratio;
        // У самого края слышимого тон сходит на нет: выше он вернулся бы другой нотой.
        let room = ((0.47 * panel.rate - above) / (0.05 * panel.rate)).clamp(0.0, 1.0);
        let left = 1.0 - gone;
        let weight = room * left * left * fall(5.0 * gone + step * (1.9 - 1.6 * bright));
        // Левый и правый голоса одного тона чуть расходятся: колокольчик медленно мерцает.
        let own = ratio * (1.0 + side * panel.width * 0.0004 * (step + 1.0));
        let phase = note
            .course
            .phase(age, own)
            .0
            .wrapping_add(turned(climb * ratio).0);
        let spot = if number % 2 == 0 { -0.4 } else { 0.4 } * step.min(1.0) * panel.width;
        sum += sine(Phase(phase)) * weight * panned(pan + spot, channel, panel.channels);
    }
    let tick = noise(panel.seed ^ note.seed, age) * fall(seconds / 0.004) * 0.12 * bright;
    let sound = sum + tick * panned(pan, channel, panel.channels);
    sound * 0.5 * eased(seconds / 0.0015) * note.fade(at) * note.strength
}
