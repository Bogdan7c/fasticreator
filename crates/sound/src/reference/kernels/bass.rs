//! Бас: один голос ровно посередине, с щипком в начале и октавой снизу.
use super::{
    Carried, Work,
    tools::{held, panned},
};
use crate::{
    score::SoundingNote,
    wave::{Phase, fall, sine},
};

const MOST_HARMONICS: f32 = 48.0;

#[derive(Clone, Copy)]
struct Panel {
    brightness: f32,
    punch: f32,
    sub: f32,
    rate: f32,
}

pub(super) fn bass(work: &mut Work<'_>) {
    let [mut level, mut brightness, mut punch, mut sub] = work.curves();
    let channels = work.channels;
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let panel = Panel {
            brightness: brightness.value(at),
            punch: punch.value(at),
            sub: sub.value(at),
            rate: work.orders.hertz as f32,
        };
        let mut sum = [0.0; 2];
        for (note, words) in work.notes() {
            if let Some(age) = note.age(at) {
                let own = plucked(note, words, (age, at), &panel);
                let pan = words.number(2);
                sum[0] += own * panned(pan, 0, channels);
                sum[1] += own * panned(pan, 1, channels);
            }
        }
        let level = level.value(at);
        work.put_sides(frame, sum.map(|side| side * level));
    }
}

fn plucked(note: &SoundingNote, words: Carried<'_>, (age, at): (u32, i32), panel: &Panel) -> f32 {
    let [attack, release] = [0, 1].map(|place| words.number(place));
    let seconds = age as f32 / panel.rate;
    let released = note.released(at) as f32 / panel.rate;
    let envelope = held(seconds, released, attack, release);
    let pitch = note.course.hertz(age, panel.rate);
    let open = 9000.0 * fall((1.0 - panel.brightness) * 4.6);
    let open = open * (0.5 + 0.5 * note.strength.clamp(0.0, 1.0));
    let cut = pitch + open * (1.0 + 5.0 * panel.punch * fall(seconds / 0.14));
    let last = (0.45 * panel.rate)
        .min(4.0 * cut)
        .min(MOST_HARMONICS * pitch);
    let phase = note.course.phase(age, 1.0).0;
    let mut sum = 0.0;
    let mut harmonic = 1u32;
    while harmonic as f32 * pitch < last {
        let above = harmonic as f32 * pitch;
        let share = above / cut;
        let edge = 1.0 - (above / last) * (above / last);
        let weight = edge * edge / (harmonic as f32 * (1.0 + share * share));
        sum += sine(Phase(phase.wrapping_mul(harmonic))) * weight;
        harmonic += 1;
    }
    let low = sine(note.course.phase(age, 0.5)) * panel.sub;
    let settled = 0.7 + 0.3 * fall(seconds / 0.3);
    let loudness = envelope * settled * note.fade(at) * note.strength;
    (sum * 0.6 + low * 0.7) * loudness
}
