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

// Доля, на которую за отсчёт приближается к цели то, что за `seconds` проходит всё, кроме одной тысячной.
fn approach(seconds: f32) -> f32 { return 1.0 - fall(6.907755 / (seconds * rate)); }

fn run(channel: u32) {
    var swing = Swing(cells(0u, channel), cells(1u, channel));
    var weights = vec3f(cells(2u, channel), cells(3u, channel), cells(4u, channel));
    var is_set = cells(5u, channel) > 0.0;
    let share = approach(0.02);
    for (var frame = 0u; frame < frames; frame++) {
        let wanted = u32(kind(frame));
        let goal = select(vec3f(0.0), vec3f(1.0), vec3u(0u, 1u, 2u) == vec3u(wanted));
        // Вид меняется не скачком, а за сотые доли секунды.
        weights = select(goal, weights + (goal - weights) * share, is_set);
        is_set = true;
        let hertz = cutoff(frame);
        // На самом низу звон резонанса длился бы секунды: там он прижат.
        let damping = max(1.4142135 * fall(2.65 * resonance(frame)), 5.9 / hertz);
        let bands = filtered(&swing, input(frame, channel), slope(hertz), damping);
        // Резонанс поднимает свою частоту, а остальной звук настолько же отступает.
        let even = sqrt(min(damping * 0.70710677, 1.0));
        put(frame, channel, (bands.low * weights.x + bands.high * weights.y) * even + bands.band * weights.z);
    }
    set_cells(0u, channel, swing.first);
    set_cells(1u, channel, swing.second);
    set_cells(2u, channel, weights.x);
    set_cells(3u, channel, weights.y);
    set_cells(4u, channel, weights.z);
    set_cells(5u, channel, 1.0);
}
