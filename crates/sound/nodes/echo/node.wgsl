// Доля, на которую за отсчёт приближается к цели то, что за `seconds` проходит всё, кроме одной тысячной.
fn approach(seconds: f32) -> f32 { return 1.0 - fall(6.907755 / (seconds * rate)); }

// Доля, на которую за отсчёт сдвигается простейший фильтр со срезом `hertz`.
fn follow(hertz: f32) -> f32 { return 1.0 - fall(6.2831855 * hertz / rate); }

// Исчезающе малое — это тишина.
fn quieted(sample: f32) -> f32 { return select(sample, 0.0, abs(sample) < 1e-20); }

// На шаг ближе к цели: на долю пути и ещё чуть-чуть, но не дальше неё. Без этой добавки число с плавающей точкой
// застряло бы на полдороге: малая доля малого пути уже не меняет его разрядов.
fn nearer(from_here: f32, to_there: f32, share: f32, least: f32) -> f32 {
    let left = to_there - from_here;
    if abs(left) <= least { return to_there; }
    return from_here + left * share + sign(left) * least;
}

const BACK = 2u;

// Каждый канал считает обе стороны целиком: соседний канал считается рядом с ним, и подсмотреть его память нельзя.
fn run(channel: u32) {
    // Из стороны в сторону эхо ходит только в стерео. В моно и в многоканальном звуке каждый канал повторяет себя.
    let is_stereo = channels == 2u;
    let left = select(channel, 0u, is_stereo);
    let right = select(channel, 1u, is_stereo);
    var dull = vec2f(cells(0u, channel), cells(1u, channel));
    var back = cells(BACK, channel);
    let gliding = approach(0.4);
    for (var frame = 0u; frame < frames; frame++) {
        let now = i32(frame);
        let wanted = max(round(time(frame) * rate), 1.0);
        // Новая длина набирается плавно, как у ленты, которую подкручивают.
        back = select(nearer(back, wanted, gliding, 0.02 + wanted * 2e-7), wanted, back == 0.0);
        let whole = floor(back);
        let part = back - whole;
        let across = select(0.0, width(frame), is_stereo);
        let bright = follow(18000.0 * fall(3.0 * damping(frame)));
        let near = vec2f(line(now - i32(whole), 0u, channel), line(now - i32(whole), 1u, channel));
        let far = vec2f(line(now - i32(whole) - 1, 0u, channel), line(now - i32(whole) - 1, 1u, channel));
        let first = input(frame, left);
        let second = input(frame, right);
        let past = near + (far - near) * part;
        dull = dull + (past - dull) * bright;
        dull = vec2f(quieted(dull.x), quieted(dull.y));
        let middle = (first + second) * 0.70710677;
        let entering = vec2f(first + (middle - first) * across, second * (1.0 - across));
        let returned = dull + (dull.yx - dull) * across;
        let kept = entering + returned * feedback(frame);
        set_line(now, 0u, channel, quieted(kept.x));
        set_line(now, 1u, channel, quieted(kept.y));
        let share = mix(frame);
        put(frame, channel, input(frame, channel) * (1.0 - share) + select(dull.x, dull.y, is_stereo && channel == 1u) * share);
    }
    set_cells(0u, channel, dull.x);
    set_cells(1u, channel, dull.y);
    set_cells(BACK, channel, back);
}
