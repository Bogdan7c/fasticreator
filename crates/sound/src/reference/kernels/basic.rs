//! Простейшие узлы: синус, импульсы, громкость, задержка, сглаживание и сведение.
use super::{Curve, Work};
use crate::wave::{Phase, sine};

pub(super) fn tone(work: &mut Work<'_>) {
    let [mut frequency, mut level, mut voices, mut spread] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let count = voices.value(at) as u32;
        let (first, apart) = (frequency.phase(at), spread.phase(at));
        let mut sum = 0.0;
        for voice in 0..count {
            let phase = first.0.wrapping_add(apart.0.wrapping_mul(voice));
            sum += sine(Phase(phase));
        }
        work.put_everywhere(frame, sum / count as f32 * level.value(at));
    }
}

pub(super) fn impulses(work: &mut Work<'_>) {
    let [mut level] = work.curves();
    work.told.fill(0.0);
    for hit in &work.orders.hits {
        let at = usize::try_from(hit.offset).ok();
        if let Some(frame) = at.filter(|frame| *frame < work.orders.frames as usize) {
            let sum = work.told[frame * work.channels] + hit.strength;
            work.put_everywhere(frame, sum);
        }
    }
    for frame in 0..work.orders.frames as usize {
        let sum = work.told[frame * work.channels];
        work.put_everywhere(frame, sum * level.value(frame as i32));
    }
}

pub(super) fn gain(work: &mut Work<'_>) {
    let [mut level] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let level = level.value(frame as i32);
        for channel in 0..work.channels {
            work.told[frame * work.channels + channel] = work.input(0, frame, channel) * level;
        }
    }
}

pub(super) fn delay(work: &mut Work<'_>) {
    let [mut time, mut feedback, mut mix] = work.curves();
    let hertz = work.orders.hertz as f32;
    for frame in 0..work.orders.frames as usize {
        let at = frame as i32;
        let back = ((time.value(at) * hertz).round_ties_even() as i64).max(1);
        let (feedback, share) = (feedback.value(at), mix.value(at));
        for channel in 0..work.channels {
            let fresh = work.input(0, frame, channel);
            let line = &mut work.memories[0];
            let past = line.at(frame as i64 - back, 0, channel);
            line.set(frame as i64, 0, channel, fresh + past * feedback);
            work.told[frame * work.channels + channel] = fresh * (1.0 - share) + past * share;
        }
    }
}

pub(super) fn soften(work: &mut Work<'_>) {
    let [mut reach] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let side = reach.value(frame as i32) as i64;
        let whole = (side + 1) as f32;
        for channel in 0..work.channels {
            let mut sum = 0.0;
            for step in -side..=side {
                let weight = (whole - step.abs() as f32) / (whole * whole);
                sum += work.input_at(0, frame as i64 + step, channel) * weight;
            }
            work.told[frame * work.channels + channel] = sum;
        }
    }
}

pub(super) fn mixer(work: &mut Work<'_>) {
    let mut levels: [Curve<'_>; 4] = work.curves();
    for frame in 0..work.orders.frames as usize {
        let levels = levels.each_mut().map(|level| level.value(frame as i32));
        for channel in 0..work.channels {
            let mut sum = 0.0;
            for (port, level) in levels.iter().enumerate() {
                sum += work.input(port, frame, channel) * level;
            }
            work.told[frame * work.channels + channel] = sum;
        }
    }
}
