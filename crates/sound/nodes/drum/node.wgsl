// Кривая без изломов от нуля до единицы.
fn eased(x: f32) -> f32 {
    let near = clamp(x, 0.0, 1.0);
    return near * near * (3.0 - 2.0 * near);
}

// Громкость голоса с местом `pan` в этом канале: мощность каналов вместе постоянна.
fn panned(pan: f32, channel: u32) -> f32 {
    if channels == 1u { return 1.0; }
    if channel == 0u { return sqrt(1.0 - clamp(pan, -1.0, 1.0)); }
    if channel == 1u { return sqrt(1.0 + clamp(pan, -1.0, 1.0)); }
    return 0.0;
}

// Доли оборота в целой фазе; лишние обороты отбрасываются. Множитель чуть меньше 2^32, чтобы половина оборота
// поместилась в число со знаком.
fn turned(turns: f32) -> u32 {
    return bitcast<u32>(i32((turns - round(turns)) * 4294967040.0));
}

struct Blow { age: u32, phase: u32, hertz: f32, drop: f32, decay: f32, pan: f32, salt: u32, strength: f32 }
struct Panel { hiss: f32, brightness: f32, width: f32 }

// Шум у каждого канала наполовину свой: настолько он и широк.
fn grain(blow: Blow, back: u32, channel: u32, spread: f32) -> f32 {
    let salt = seed() ^ blow.salt;
    let joint = noise(salt, blow.age - back);
    let own = noise(salt ^ (0x5bd1e995u + channel), blow.age - back);
    return joint + (own - joint) * 0.5 * spread;
}

fn beaten(blow: Blow, channel: u32, panel: Panel) -> f32 {
    let seconds = f32(blow.age) / rate;
    let pace = min(0.035, 3.0 / blow.hertz);
    let bend = 6.0 * blow.drop * blow.hertz * pace * (1.0 - fall(seconds / pace));
    let phase = blow.phase + turned(bend);
    let gone = min(seconds / blow.decay, 1.0);
    let left = (1.0 - gone) * (1.0 - gone);
    let body = sine(phase) + 0.3 * sine(phase * 2u) * fall(seconds / 0.05);
    let tone = body * left * fall(4.0 * gone);
    let now = grain(blow, 0u, channel, panel.width);
    let before = grain(blow, 1u, channel, panel.width);
    let earlier = grain(blow, 2u, channel, panel.width);
    let dark = (now + before + earlier) * 0.5;
    let bright = (now - 2.0 * before + earlier) * 0.45;
    let color = dark + (bright - dark) * panel.brightness;
    let airy = color * left * fall(7.0 * gone);
    let click = color * fall(seconds / 0.003) * 0.35 * panel.brightness;
    let struck = tone * (1.0 - panel.hiss) + airy * panel.hiss + click;
    let quick = eased(seconds / 0.0006);
    return struck * quick * 0.7 * blow.strength * panned(blow.pan, channel);
}

fn sound(frame: u32, channel: u32) -> f32 {
    if channel > 1u { return 0.0; }
    let panel = Panel(hiss(frame), brightness(frame), width(frame));
    var sum = 0.0;
    for (var index = 0u; index < hits(); index++) {
        let age = hit_age(index, frame);
        if age < 0 { continue; }
        let strength = hit_strength(index) * hit_fade(index, frame);
        let phase = hit_pitch_phase(index, frame);
        sum += beaten(Blow(u32(age), phase, hit_pitch(index), hit_drop(index), hit_decay(index), 0.0, hit_seed(index), strength), channel, panel);
    }
    for (var index = 0u; index < notes(); index++) {
        let age = note_age(index, frame);
        if age < 0 { continue; }
        let strength = note_strength(index) * note_fade(index, frame);
        let phase = note_phase(index, frame, 1.0);
        sum += beaten(Blow(u32(age), phase, note_hertz(index, frame), note_drop(index), note_decay(index), note_pan(index), note_seed(index), strength), channel, panel);
    }
    return sum * level(frame);
}
