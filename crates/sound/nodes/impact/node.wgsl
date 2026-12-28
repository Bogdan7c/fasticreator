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

// Случайная доля от нуля до единицы, единица не включена.
fn chance(salt: u32, number: u32) -> f32 { return noise(salt, number) * 0.5 + 0.5; }

struct Blow { age: u32, phase: u32, hertz: f32, decay: f32, pan: f32, salt: u32, strength: f32 }
struct Panel { rumble: f32, debris: f32, brightness: f32, width: f32 }

// Осколков в одном ударе.
const SPLINTERS = 40u;
// Полосы шума: сколько раз в секунду он меняется, сколько в нём силы и какую долю удара он звучит.
const BANDS = 6u;
const SPEEDS = array<u32, 6>(180u, 420u, 980u, 2300u, 5400u, 11000u);
const SHARES = array<f32, 6>(1.0, 0.9, 0.8, 0.7, 0.6, 0.5);
const LENGTHS = array<f32, 6>(0.6, 0.45, 0.32, 0.22, 0.14, 0.08);

// Шум, который меняется `speed` раз в секунду и плавно идёт от числа к числу. Соседние числа вычтены друг из друга,
// поэтому постоянной составляющей в нём нет.
fn rustle(salt: u32, age: u32, speed: u32) -> f32 {
    let length = max(u32(rate) / speed, 1u);
    let place = age / length;
    let share = eased(f32(age % length) / f32(length));
    let first = noise(salt, place);
    let second = noise(salt, place + 1u);
    let third = noise(salt, place + 2u);
    let from_here = second - first;
    let to_there = third - second;
    return from_here + (to_there - from_here) * share;
}

fn lot(salt: u32, part: u32) -> u32 { return u32(chance(salt, part) * 65536.0); }

// Один осколок: короткий звон в свой миг, на своей высоте и в своём месте. Всё в целых числах: на долю отсчёта
// сдвинутый осколок звучал бы у видеокарты и процессора по-разному.
fn splinter(blow: Blow, number: u32, channel: u32, spread: f32) -> f32 {
    let salt = seed() ^ blow.salt ^ (0x1000u + number * 8u);
    let hertz = u32(rate);
    let moment = lot(salt, 0u);
    // Сначала сыплется густо, потом всё реже.
    let sooner = (moment * moment) >> 16u;
    let span = u32(blow.decay * rate * 0.6);
    let falls_at = (((span >> 4u) * (sooner >> 4u)) >> 8u) + hertz / 50u;
    // В каждый миг звенят один-два осколка из сорока: остальным хватает одной проверки.
    if blow.age < falls_at || blow.age >= falls_at + hertz / 100u + hertz / 12u { return 0.0; }
    let lasts = hertz / 100u + ((hertz / 12u) >> 4u) * (lot(salt, 2u) >> 4u) / 4096u * 16u;
    if blow.age >= falls_at + lasts { return 0.0; }
    let age = blow.age - falls_at;
    let pitch = min(900u + ((5200u * (lot(salt, 1u) >> 4u)) >> 12u), hertz / 4u);
    let step = ((pitch * 65536u) / hertz) << 16u;
    let gone = f32(age) / f32(lasts);
    let wave = sine(step * age) + 0.5 * sine((step / 5u * 8u) * age);
    let ring = wave * (1.0 - gone) * (1.0 - gone) * fall(4.0 * gone) * eased(f32(age) / (0.001 * rate));
    let quieter = 1.0 - 0.8 * f32(moment) / 65536.0;
    let force = chance(salt, 3u);
    let spot = noise(salt, 4u) * spread;
    return ring * quieter * force * force * panned(spot, channel);
}

fn crashed(blow: Blow, channel: u32, panel: Panel) -> f32 {
    let seconds = f32(blow.age) / rate;
    let gone = min(seconds / blow.decay, 1.0);
    let left = (1.0 - gone) * (1.0 - gone);
    let own = seed() ^ blow.salt;
    let pace = min(0.09, 5.0 / blow.hertz);
    let bend = 2.5 * blow.hertz * pace * (1.0 - fall(seconds / pace));
    let phase = blow.phase + turned(bend);
    let low = sine(phase)
        + 0.7 * sine(phase * 2u) * fall(seconds / 0.6)
        + 0.45 * sine(phase * 3u) * fall(seconds / 0.35);
    let boom = low * left * fall(3.5 * gone);
    var speeds = SPEEDS;
    var shares = SHARES;
    var lengths = LENGTHS;
    var cloud = 0.0;
    for (var number = 0u; number < BANDS; number++) {
        let salt = own ^ (number * 2u + 2u);
        let joint = rustle(salt, blow.age, speeds[number]);
        let apart = rustle(salt ^ (0x5bd1e995u + channel), blow.age, speeds[number]);
        let mixed = joint + (apart - joint) * 0.7 * panel.width;
        let tilt = fall(f32(number) * 0.7 * (1.0 - panel.brightness));
        cloud += mixed * shares[number] * tilt * fall(6.0 * gone / lengths[number]);
    }
    var dust = 0.0;
    for (var number = 0u; number < SPLINTERS; number++) { dust += splinter(blow, number, channel, panel.width); }
    let crash = boom * 0.6 + (cloud * left * panel.rumble + dust * 0.5 * panel.debris);
    return crash * eased(seconds / 0.002) * blow.strength * panned(blow.pan, channel) * 0.7;
}

fn sound(frame: u32, channel: u32) -> f32 {
    if channel > 1u { return 0.0; }
    let panel = Panel(rumble(frame), debris(frame), brightness(frame), width(frame));
    var sum = 0.0;
    for (var index = 0u; index < hits(); index++) {
        let age = hit_age(index, frame);
        if age < 0 { continue; }
        let strength = hit_strength(index) * hit_fade(index, frame);
        sum += crashed(Blow(u32(age), hit_pitch_phase(index, frame), hit_pitch(index), hit_decay(index), 0.0, hit_seed(index), strength), channel, panel);
    }
    for (var index = 0u; index < notes(); index++) {
        let age = note_age(index, frame);
        if age < 0 { continue; }
        let strength = note_strength(index) * note_fade(index, frame);
        sum += crashed(Blow(u32(age), note_phase(index, frame, 1.0), note_hertz(index, frame), note_decay(index), note_pan(index), note_seed(index), strength), channel, panel);
    }
    return sum * level(frame);
}
