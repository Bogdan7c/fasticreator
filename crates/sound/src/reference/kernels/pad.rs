//! Мягкий протяжный звук: на каждую ноту хор чуть расстроенных голосов.
use super::{
    Carried, Work,
    tools::{any_phase, held, panned, slow_step},
};
use crate::{
    score::SoundingNote,
    wave::{Phase, fall, noise, sine},
};

const MOST_VOICES: usize = 7;
/// Гармоник у низкой ноты не больше: выше их уже не отличить от шума.
const MOST_HARMONICS: f32 = 48.0;

/// Ручки, общие для всех нот этого отсчёта.
#[derive(Clone, Copy)]
struct Panel {
    brightness: f32,
    motion: f32,
    width: f32,
    rate: f32,
    hertz: u32,
    seed: u32,
    channels: usize,
}

/// Чем занят один голос хора в этом отсчёте.
#[derive(Clone, Copy, Default)]
struct Singer {
    phase: Phase,
    sides: [f32; 2],
}

pub(super) fn pad(work: &mut Work<'_>) {
    let [mut level, mut brightness, mut motion, mut width] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let panel = Panel {
            brightness: brightness.value(at),
            motion: motion.value(at),
            width: width.value(at),
            rate: work.orders.hertz as f32,
            hertz: work.orders.hertz,
            seed: work.orders.seed,
            channels: work.channels,
        };
        let mut sum = [0.0; 2];
        for (note, words) in work.notes() {
            if let Some(age) = note.age(at) {
                let own = sung(note, words, (age, at), &panel);
                sum = [sum[0] + own[0], sum[1] + own[1]];
            }
        }
        let level = level.value(at);
        work.put_sides(frame, sum.map(|side| side * level));
    }
}

fn sung(note: &SoundingNote, words: Carried<'_>, (age, at): (u32, i32), panel: &Panel) -> [f32; 2] {
    let [attack, release, detune] = [0, 1, 2].map(|place| words.number(place));
    let (count, pan) = (words.number(3) as u32, words.number(4));
    let own = panel.seed ^ note.seed;
    let released = note.released(at) as f32 / panel.rate;
    let envelope = held(age as f32 / panel.rate, released, attack, release);
    let pitch = note.course.hertz(age, panel.rate);
    let sway = |number: u32, pace: f32| {
        let step = slow_step(pace, panel.hertz);
        let start = any_phase(own, 64 + number).0;
        sine(Phase(start.wrapping_add(step.wrapping_mul(age))))
    };
    // Ниже среза гармоники звучат в полную силу, выше стихают; сам срез медленно дышит.
    let open = 19_200.0 * fall((1.0 - panel.brightness) * 4.85);
    let open = open * (0.5 + 0.5 * note.strength.clamp(0.0, 1.0));
    let cut = pitch + open * (1.0 + 0.3 * panel.motion * sway(0, 0.13));
    let last = (0.45 * panel.rate)
        .min(4.0 * cut)
        .min(MOST_HARMONICS * pitch);
    let mut singers = [Singer::default(); MOST_VOICES];
    for (number, singer) in (0..count).zip(&mut singers) {
        let place = if count == 1 {
            0.0
        } else {
            2.0 * number as f32 / (count - 1) as f32 - 1.0
        };
        let apart = place + 0.15 * noise(own, 32 + number);
        let pace = 0.07 + 0.045 * number as f32;
        let swing = 1.0 + 0.4 * panel.motion * sway(1 + number, pace);
        // Соседи по высоте стоят на разных сторонах.
        let side = if number % 2 == 0 { place } else { -place };
        let spot = pan + side * panel.width;
        let phase = note.course.phase(age, 1.0 + apart * detune * 0.0175);
        *singer = Singer {
            phase: Phase(phase.0.wrapping_add(any_phase(own, number).0)),
            sides: [0, 1].map(|channel| swing * panned(spot, channel, panel.channels)),
        };
    }
    let mut sum = [0.0f32; 2];
    let mut harmonic = 1u32;
    while harmonic as f32 * pitch < last {
        let above = harmonic as f32 * pitch;
        let share = above / cut;
        // К последней гармонике вес сходит на нет, поэтому подвижный срез не щёлкает.
        let edge = 1.0 - (above / last) * (above / last);
        let weight = edge * edge / (harmonic as f32 * (1.0 + share * share));
        for singer in &singers[..count as usize] {
            let wave = sine(Phase(singer.phase.0.wrapping_mul(harmonic))) * weight;
            sum[0] += wave * singer.sides[0];
            sum[1] += wave * singer.sides[1];
        }
        harmonic += 1;
    }
    let loudness = envelope * note.fade(at) * note.strength;
    let scale = loudness * 0.3 / (count as f32).sqrt();
    sum.map(|side| side * scale)
}
