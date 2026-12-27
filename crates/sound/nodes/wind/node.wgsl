// Кривая без изломов от нуля до единицы.
fn eased(x: f32) -> f32 {
    let near = clamp(x, 0.0, 1.0);
    return near * near * (3.0 - 2.0 * near);
}

// Исчезающе малое — это тишина.
fn quieted(sample: f32) -> f32 { return select(sample, 0.0, abs(sample) < 1e-20); }

// Фильтр на двух накопителях, каждый — точный интеграл по трапециям: устойчив, как бы быстро ни менялся срез.
struct Swing { first: f32, second: f32 }
struct Bands { low: f32, band: f32, high: f32 }
fn filtered(swing: ptr<function, Swing>, sample: f32, slope: f32, damping: f32) -> Bands {
    let share = 1.0 / (1.0 + slope * (slope + damping));
    let ahead = sample - (*swing).second;
    let band = share * ((*swing).first + slope * ahead);
    let low = (*swing).second + slope * band;
    (*swing).first = quieted(2.0 * band - (*swing).first);
    (*swing).second = quieted(2.0 * low - (*swing).second);
    return Bands(low, damping * band, sample - damping * band - low);
}
// Наклон накопителя для среза `hertz`: тангенс половины шага фазы.
fn slope(hertz: f32) -> f32 {
    let half = u32(clamp(hertz, 1.0, 0.45 * rate) / rate * 0.5 * 4294967296.0);
    return sine(half) / sine(half + 0x40000000u);
}

// Доля, на которую за отсчёт сдвигается простейший фильтр со срезом `hertz`.
fn follow(hertz: f32) -> f32 { return 1.0 - fall(6.2831855 * hertz / rate); }

// Случайная величина от -1 до 1, которая плавно идёт от числа к числу, по `length` отсчётов на каждое.
fn drift(salt: u32, now: u32, length: u32) -> f32 {
    let place = now / length;
    let from_here = noise(salt, place);
    return from_here + (noise(salt, place + 1u) - from_here) * eased(f32(now % length) / f32(length));
}

fn shared_drift(salt: u32, own: u32, now: u32, length: u32, spread: f32) -> f32 {
    let joint = drift(seed() ^ salt, now, length);
    return joint + (drift(own ^ salt, now, length) - joint) * 0.5 * spread;
}

fn run(channel: u32) {
    let hertz = u32(rate);
    let own = seed() ^ (0x5bd1e995u + channel);
    var lower = Swing(swings(0u, channel), swings(1u, channel));
    var upper = Swing(swings(2u, channel), swings(3u, channel));
    var deep = Swing(swings(4u, channel), swings(5u, channel));
    var dull = swings(6u, channel);
    for (var frame = 0u; frame < frames; frame++) {
        let now = moment(frame);
        let spread = width(frame);
        let slow = shared_drift(1u, own, now, hertz * 3u / 2u, spread);
        let quick = shared_drift(2u, own, now, hertz * 2u / 5u, spread);
        let force = gust(frame) * (1.0 + wander(frame) * (0.6 * slow + 0.35 * quick));
        let joint = noise(seed(), now);
        let hiss = joint + (noise(own, now) - joint) * spread * 0.8;
        // Сильный ветер звучит выше и ярче слабого.
        let center = (150.0 + 750.0 * force) * (0.6 + 0.8 * brightness(frame));
        let damping = 1.4 * fall(2.6 * howl(frame));
        // Ветер мягче белого шума: чем дальше от его середины, тем меньше верха.
        dull = quieted(dull + (hiss - dull) * follow(center * 2.5));
        let whistle = filtered(&lower, dull, slope(center), damping).band;
        let edge = filtered(&upper, dull, slope(center * 2.6), damping * 1.3).band;
        let hum = filtered(&deep, hiss, slope(90.0), 1.2).band;
        // Узкая полоса пропускает меньше шума: громкость от воя не падает.
        let narrow = 1.0 / sqrt(damping);
        let body = (whistle * 1.9 + edge * (0.4 + force)) * narrow + hum * 1.2;
        put(frame, channel, body * force * sqrt(force) * level(frame));
    }
    set_swings(0u, channel, lower.first);
    set_swings(1u, channel, lower.second);
    set_swings(2u, channel, upper.first);
    set_swings(3u, channel, upper.second);
    set_swings(4u, channel, deep.first);
    set_swings(5u, channel, deep.second);
    set_swings(6u, channel, dull);
}
