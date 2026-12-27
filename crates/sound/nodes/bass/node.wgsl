// Кривая без изломов от нуля до единицы.
fn eased(x: f32) -> f32 {
    let near = clamp(x, 0.0, 1.0);
    return near * near * (3.0 - 2.0 * near);
}

// Атака, а после отпускания спад до полной тишины. Время в секундах; `released` меньше нуля, пока ноту держат.
fn held(age: f32, released: f32, attack: f32, release: f32) -> f32 {
    let passed = max(released, 0.0);
    let left = clamp(1.0 - passed / release, 0.0, 1.0);
    return eased((age - passed) / attack) * left * left * left;
}

// Громкость голоса с местом `pan` в этом канале: мощность каналов вместе постоянна.
fn panned(pan: f32, channel: u32) -> f32 {
    if channels == 1u { return 1.0; }
    if channel == 0u { return sqrt(1.0 - clamp(pan, -1.0, 1.0)); }
    if channel == 1u { return sqrt(1.0 + clamp(pan, -1.0, 1.0)); }
    return 0.0;
}

const MOST_HARMONICS = 48.0;

struct Panel { brightness: f32, punch: f32, sub: f32 }

fn plucked(index: u32, frame: u32, panel: Panel) -> f32 {
    let age = note_age(index, frame);
    if age < 0 { return 0.0; }
    let seconds = f32(age) / rate;
    let released = f32(note_released(index, frame)) / rate;
    let envelope = held(seconds, released, note_attack(index), note_release(index));
    let pitch = note_hertz(index, frame);
    let hardest = 0.5 + 0.5 * clamp(note_strength(index), 0.0, 1.0);
    let open = 9000.0 * fall((1.0 - panel.brightness) * 4.6) * hardest;
    let cut = pitch + open * (1.0 + 5.0 * panel.punch * fall(seconds / 0.14));
    let last = min(min(0.45 * rate, 4.0 * cut), MOST_HARMONICS * pitch);
    let phase = note_phase(index, frame, 1.0);
    var sum = 0.0;
    for (var harmonic = 1u; f32(harmonic) * pitch < last; harmonic++) {
        let above = f32(harmonic) * pitch;
        let share = above / cut;
        let edge = 1.0 - (above / last) * (above / last);
        let weight = edge * edge / (f32(harmonic) * (1.0 + share * share));
        sum += sine(phase * harmonic) * weight;
    }
    let low = sine(note_phase(index, frame, 0.5)) * panel.sub;
    let settled = 0.7 + 0.3 * fall(seconds / 0.3);
    let loudness = envelope * settled * note_fade(index, frame) * note_strength(index);
    return (sum * 0.6 + low * 0.7) * loudness;
}

fn sound(frame: u32, channel: u32) -> f32 {
    let panel = Panel(brightness(frame), punch(frame), sub(frame));
    var sum = 0.0;
    for (var index = 0u; index < notes(); index++) {
        sum += plucked(index, frame, panel) * panned(note_pan(index), channel);
    }
    return sum * level(frame);
}
