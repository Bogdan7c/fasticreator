// Доля, на которую за отсчёт приближается к цели то, что за `seconds` проходит всё, кроме одной тысячной.
fn approach(seconds: f32) -> f32 { return 1.0 - fall(6.907755 / (seconds * rate)); }

// Доля, на которую за отсчёт сдвигается простейший фильтр со срезом `hertz`.
fn follow(hertz: f32) -> f32 { return 1.0 - fall(6.2831855 * hertz / rate); }

// Исчезающе малое — это тишина.
fn quieted(sample: f32) -> f32 { return select(sample, 0.0, abs(sample) < 1e-20); }

// Шаг фазы медленного качания. Делятся целые числа: дробное деление ошиблось бы в последнем разряде, и за минуту
// фаза разошлась бы с эталоном.
fn slow_step(hertz: f32) -> u32 { return u32(hertz * 4294967296.0) / u32(rate); }

// На шаг ближе к цели: на долю пути и ещё чуть-чуть, но не дальше неё. Без этой добавки число с плавающей точкой
// застряло бы на полдороге: малая доля малого пути уже не меняет его разрядов.
fn nearer(from_here: f32, to_there: f32, share: f32, least: f32) -> f32 {
    let left = to_there - from_here;
    if abs(left) <= least { return to_there; }
    return from_here + left * share + sign(left) * least;
}

// Длины задержек в секундах: у левого и правого каналов разные, и друг на друга они не делятся.
const LINES = 8u;
const LENGTHS = array<array<f32, 8>, 2>(
    array<f32, 8>(0.0437, 0.0522, 0.0605, 0.0683, 0.0767, 0.0858, 0.0961, 0.1063),
    array<f32, 8>(0.0459, 0.0541, 0.0589, 0.0701, 0.0749, 0.0887, 0.0937, 0.1091),
);
const BLURS = 4u;
const BLUR_LENGTHS = array<vec4f, 2>(
    vec4f(0.00477, 0.00359, 0.01273, 0.00931),
    vec4f(0.00503, 0.00341, 0.01189, 0.00977),
);
const BLUR_SHARES = vec4f(0.75, 0.75, 0.625, 0.625);
// Кто кому сколько отдаёт: строка — кому, столбец — кто. Энергия не теряется и не прибывает, а самой себе линия не
// отдаёт ничего, поэтому на своей длине не звенит.
const EXCHANGE = array<array<vec4f, 2>, 8>(
    array<vec4f, 2>(vec4f(0.0, 1.0, 1.0, 1.0), vec4f(1.0, 1.0, 1.0, 1.0)),
    array<vec4f, 2>(vec4f(-1.0, 0.0, 1.0, 1.0), vec4f(-1.0, 1.0, -1.0, -1.0)),
    array<vec4f, 2>(vec4f(-1.0, -1.0, 0.0, 1.0), vec4f(1.0, -1.0, 1.0, -1.0)),
    array<vec4f, 2>(vec4f(-1.0, -1.0, -1.0, 0.0), vec4f(1.0, 1.0, -1.0, 1.0)),
    array<vec4f, 2>(vec4f(-1.0, 1.0, -1.0, -1.0), vec4f(0.0, 1.0, 1.0, -1.0)),
    array<vec4f, 2>(vec4f(-1.0, -1.0, 1.0, -1.0), vec4f(-1.0, 0.0, 1.0, 1.0)),
    array<vec4f, 2>(vec4f(-1.0, 1.0, -1.0, 1.0), vec4f(-1.0, -1.0, 0.0, 1.0)),
    array<vec4f, 2>(vec4f(-1.0, 1.0, 1.0, -1.0), vec4f(1.0, -1.0, -1.0, 0.0)),
);
// Единица на корень из семи.
const EVEN = 0.37796447;
// Линия памяти, где звук ждёт своего начала, и числа между отсчётами: срез низа и размер.
const WAITING = 12u;
const LOW = 8u;
const SPREAD = 9u;

fn run(channel: u32) {
    let hertz = u32(rate);
    let room = channel % 2u;
    // Соседа слышно только в стерео: в многоканальном звуке у каждого динамика своё помещение.
    let partner = select(channel, channel ^ 1u, channels == 2u);
    var lengths = LENGTHS[room];
    var blur_lengths = BLUR_LENGTHS[room];
    var blur_shares = BLUR_SHARES;
    var exchange = EXCHANGE;
    var dull: array<f32, 8>;
    for (var line = 0u; line < LINES; line++) { dull[line] = cells(line, channel); }
    var low = cells(LOW, channel);
    var spread = cells(SPREAD, channel);
    let settling = approach(0.6);
    var turns: array<u32, 8>;
    for (var line = 0u; line < LINES; line++) { turns[line] = slow_step(0.09 + 0.06 * f32(line)); }
    for (var frame = 0u; frame < frames; frame++) {
        let now = i32(frame);
        // Размер меняется плавно: линии при этом подтягивают высоту, как лента, но не щёлкают.
        let wanted = 0.25 + 0.75 * size(frame);
        spread = select(nearer(spread, wanted, settling, 1e-6), wanted, spread == 0.0);
        // Сначала всё, что читают из памяти, потом счёт, а запись в конце. Ждать память видеокарте дольше, чем считать, и
        // так она ждёт один раз на отсчёт, а не на каждую задержку. Самая короткая из них длиннее сотни отсчётов, поэтому
        // ничего из записанного здесь же в прочитанном нет; только ожидание начала бывает нулевым.
        let dry = input(frame, channel);
        let beside = input(frame, partner);
        let waits = i32(round(delay(frame) * rate));
        let waited = tank(now - waits, WAITING, channel);
        let blurred = vec4f(
            tank(now - i32(blur_lengths.x * rate), LINES, channel),
            tank(now - i32(blur_lengths.y * rate), LINES + 1u, channel),
            tank(now - i32(blur_lengths.z * rate), LINES + 2u, channel),
            tank(now - i32(blur_lengths.w * rate), LINES + 3u, channel),
        );
        let turned = moment(frame);
        var parts: array<f32, 8>;
        var near: array<f32, 8>;
        var far: array<f32, 8>;
        for (var line = 0u; line < LINES; line++) {
            // Длина каждой линии чуть гуляет: иначе эхо звенело бы на собственных нотах.
            let turning = turns[line] * turned + line * 0x2f5a1d37u;
            let back = lengths[line] * spread * rate + 0.0006 * rate * sine(turning);
            let whole = floor(back);
            parts[line] = back - whole;
            near[line] = tank(now - i32(whole), line, channel);
            far[line] = tank(now - i32(whole) - 1, line, channel);
        }
        let both = dry * 0.7 + beside * 0.3;
        low = quieted(low + (both - low) * follow(low_cut(frame)));
        let entered = both - low;
        set_tank(now, WAITING, channel, entered);
        var fresh = select(waited, entered, waits == 0);
        for (var blur = 0u; blur < BLURS; blur++) {
            let past = blurred[blur];
            let kept = quieted(fresh + past * blur_shares[blur]);
            set_tank(now, LINES + blur, channel, kept);
            fresh = past - kept * blur_shares[blur];
        }
        let bright = follow(16000.0 * fall(2.5 * damping(frame)));
        let seconds = decay(frame);
        var heard: array<f32, 8>;
        var mixed: array<f32, 8>;
        for (var line = 0u; line < LINES; line++) {
            heard[line] = near[line] + (far[line] - near[line]) * parts[line];
            dull[line] = quieted(dull[line] + (heard[line] - dull[line]) * bright);
            mixed[line] = dull[line] * fall(6.907755 * (lengths[line] * spread) / seconds);
        }
        let first = vec4f(mixed[0], mixed[1], mixed[2], mixed[3]);
        let second = vec4f(mixed[4], mixed[5], mixed[6], mixed[7]);
        var tail = 0.0;
        for (var line = 0u; line < LINES; line++) {
            let returned = dot(exchange[line][0], first) + dot(exchange[line][1], second);
            let entering = fresh * select(-0.5, 0.5, line % 2u == 0u);
            set_tank(now, line, channel, quieted(entering + returned * EVEN));
            tail += heard[line] * select(-1.0, 1.0, line % 4u < 2u);
        }
        // Долгое эхо копит больше звука: громкость выравнивается, чтобы ручка меняла длину, а не силу.
        let kept = fall(6.907755 * 0.0738 * spread / seconds);
        let wet = fresh * 0.35 + tail * sqrt(1.0 - kept * kept) * 0.9;
        put(frame, channel, dry * (1.0 - mix(frame)) + wet * mix(frame));
    }
    for (var line = 0u; line < LINES; line++) { set_cells(line, channel, dull[line]); }
    set_cells(LOW, channel, low);
    set_cells(SPREAD, channel, spread);
}
