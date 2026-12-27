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

// Случайная доля от нуля до единицы, единица не включена.
fn chance(salt: u32, number: u32) -> f32 { return noise(salt, number) * 0.5 + 0.5; }

fn any_phase(salt: u32, number: u32) -> u32 { return u32(chance(salt, number) * 4294967296.0); }

// Шаг фазы медленного качания. Делятся целые числа: дробное деление ошиблось бы в последнем разряде, и за минуту
// фаза разошлась бы с эталоном.
fn slow_step(hertz: f32) -> u32 { return u32(hertz * 4294967296.0) / u32(rate); }

// Гармоник у низкой ноты не больше: выше их уже не отличить от шума.
const MOST_HARMONICS = 48.0;

struct Singer { phase: u32, loudness: f32 }
// Ручки читаются один раз на отсчёт: в циклах по нотам и голосам их поиск стоил бы дороже самого звука.
struct Panel { brightness: f32, motion: f32, width: f32 }

fn sway(own: u32, number: u32, pace: f32, age: u32) -> f32 {
    return sine(any_phase(own, 64u + number) + slow_step(pace) * age);
}

// Один из `count` голосов ноты: своя высота, своё место в стереокартине и своё медленное дыхание.
fn singer(index: u32, frame: u32, channel: u32, number: u32, count: u32, own: u32, panel: Panel) -> Singer {
    let age = u32(note_age(index, frame));
    var place = 0.0;
    if count > 1u { place = 2.0 * f32(number) / f32(count - 1u) - 1.0; }
    let apart = place + 0.15 * noise(own, 32u + number);
    let pace = 0.07 + 0.045 * f32(number);
    let swing = 1.0 + 0.4 * panel.motion * sway(own, 1u + number, pace, age);
    // Соседи по высоте стоят на разных сторонах.
    let side = select(-place, place, number % 2u == 0u);
    let spot = note_pan(index) + side * panel.width;
    let phase = note_phase(index, frame, 1.0 + apart * note_detune(index) * 0.0175);
    return Singer(phase + any_phase(own, number), swing * panned(spot, channel));
}

fn sung(index: u32, frame: u32, channel: u32, panel: Panel) -> f32 {
    let age = note_age(index, frame);
    if age < 0 { return 0.0; }
    let own = seed() ^ note_seed(index);
    let released = f32(note_released(index, frame)) / rate;
    let envelope = held(f32(age) / rate, released, note_attack(index), note_release(index));
    let pitch = note_hertz(index, frame);
    // Ниже среза гармоники звучат в полную силу, выше стихают; сам срез медленно дышит.
    let hardest = 0.5 + 0.5 * clamp(note_strength(index), 0.0, 1.0);
    let open = 19200.0 * fall((1.0 - panel.brightness) * 4.85) * hardest;
    let cut = pitch + open * (1.0 + 0.3 * panel.motion * sway(own, 0u, 0.13, u32(age)));
    let last = min(min(0.45 * rate, 4.0 * cut), MOST_HARMONICS * pitch);
    let count = min(u32(note_voices(index)), 7u);
    var singers: array<Singer, 7>;
    for (var number = 0u; number < count; number++) {
        singers[number] = singer(index, frame, channel, number, count, own, panel);
    }
    var sum = 0.0;
    for (var harmonic = 1u; f32(harmonic) * pitch < last; harmonic++) {
        let above = f32(harmonic) * pitch;
        let share = above / cut;
        // К последней гармонике вес сходит на нет, поэтому подвижный срез не щёлкает.
        let edge = 1.0 - (above / last) * (above / last);
        let weight = edge * edge / (f32(harmonic) * (1.0 + share * share));
        for (var number = 0u; number < count; number++) {
            sum += sine(singers[number].phase * harmonic) * weight * singers[number].loudness;
        }
    }
    let loudness = envelope * note_fade(index, frame) * note_strength(index);
    return sum * (loudness * 0.3 / sqrt(f32(count)));
}

fn sound(frame: u32, channel: u32) -> f32 {
    if channel > 1u { return 0.0; }
    let panel = Panel(brightness(frame), motion(frame), width(frame));
    var sum = 0.0;
    for (var index = 0u; index < notes(); index++) { sum += sung(index, frame, channel, panel); }
    return sum * level(frame);
}
