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

// Во сколько раз каждый тон выше самой ноты: у струны и у металла.
const TONES = 8u;
const SOFT = array<f32, 8>(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0);
const METALLIC = array<f32, 8>(1.0, 2.0, 2.76, 4.1, 5.4, 6.9, 8.93, 11.0);

struct Panel { brightness: f32, width: f32 }

fn struck(index: u32, frame: u32, channel: u32, panel: Panel) -> f32 {
    let age = note_age(index, frame);
    if age < 0 { return 0.0; }
    let seconds = f32(age) / rate;
    let pitch = note_hertz(index, frame);
    let bright = panel.brightness * (0.5 + 0.5 * clamp(note_strength(index), 0.0, 1.0));
    // Капля: высота подъезжает снизу. Оборотов при этом набирается немного, и точности `f32` на них хватает.
    let pace = min(0.03, 8.0 / pitch);
    let climb = -0.6 * note_drop(index) * pitch * pace * (1.0 - fall(seconds / pace));
    let side = select(1.0, -1.0, channel == 0u);
    var soft = SOFT;
    var metallic = METALLIC;
    var sum = 0.0;
    for (var number = 0u; number < TONES; number++) {
        let step = f32(number);
        let gone = seconds * (1.0 + 0.55 * step) / note_decay(index);
        // Каждый следующий тон смолкает раньше: дальше считать нечего.
        if gone >= 1.0 { break; }
        let ratio = soft[number] + (metallic[number] - soft[number]) * note_metal(index);
        let above = pitch * ratio;
        // У самого края слышимого тон сходит на нет: выше он вернулся бы другой нотой.
        let room = clamp((0.47 * rate - above) / (0.05 * rate), 0.0, 1.0);
        let left = 1.0 - gone;
        let weight = room * left * left * fall(5.0 * gone + step * (1.9 - 1.6 * bright));
        // Левый и правый голоса одного тона чуть расходятся: колокольчик медленно мерцает.
        let own = ratio * (1.0 + side * panel.width * 0.0004 * (step + 1.0));
        let phase = note_phase(index, frame, own) + turned(climb * ratio);
        let spot = select(0.4, -0.4, number % 2u == 0u) * min(step, 1.0) * panel.width;
        sum += sine(phase) * weight * panned(note_pan(index) + spot, channel);
    }
    let tick = noise(seed() ^ note_seed(index), u32(age)) * fall(seconds / 0.004) * 0.12 * bright;
    let ringing = sum + tick * panned(note_pan(index), channel);
    return ringing * 0.5 * eased(seconds / 0.0015) * note_fade(index, frame) * note_strength(index);
}

fn sound(frame: u32, channel: u32) -> f32 {
    if channel > 1u { return 0.0; }
    let panel = Panel(brightness(frame), width(frame));
    var sum = 0.0;
    for (var index = 0u; index < notes(); index++) { sum += struck(index, frame, channel, panel); }
    return sum * level(frame);
}
