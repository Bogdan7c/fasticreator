// Свёртка окном 3 × 3 сразу по двум картинкам: подробной и маленькой, увеличенной вдвое. Увеличенной
// картинки в памяти нет: её точки складываются из соседних точек маленькой прямо здесь.
//
// За краем обе картинки пусты, но сама маленькая при увеличении тянется дальше своего края.
// Одно вычисление — четыре выхода одной точки.
const INPUTS = DETAILS + SMALLS;

// Из каких трёх соседних точек маленькой картинки и с какой долей складывается точка большой: `tap` — слева
// от своей, своя или справа.
fn shares(is_odd: bool, tap: u32) -> vec3f {
    let place = tap + select(0u, 1u, is_odd);
    switch place {
        case 0u: { return vec3f(0.75, 0.25, 0.0); }
        case 1u: { return vec3f(0.25, 0.75, 0.0); }
        case 2u: { return vec3f(0.0, 0.75, 0.25); }
        default: { return vec3f(0.0, 0.25, 0.75); }
    }
}

fn weigh(table: u32, seen: vec4f) -> vec4f {
    return mat4x4f(weight[table], weight[table + 1u], weight[table + 2u], weight[table + 3u]) * seen;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    // Соседние вычисления берут одни и те же веса: таблица больше кеша видеокарты.
    const PLACES = WIDTH * HEIGHT;
    let output = id.x / PLACES;
    let place = id.x % PLACES;
    let at = vec2i(vec2u(place % WIDTH, place / WIDTH));
    let size = vec2i(i32(WIDTH), i32(HEIGHT));
    let table = output * 9u * INPUTS * 4u;
    var sum = bias[output];
    for (var point = 0u; point < 9u; point++) {
        let near = at + vec2i(vec2u(point % 3u, point / 3u)) - 1;
        if any(near < vec2i(0)) || any(near >= size) { continue; }
        let seen = details_start + (u32(near.y) * WIDTH + u32(near.x)) * DETAILS;
        for (var quad = 0u; quad < DETAILS; quad++) {
            sum += weigh(table + (point * INPUTS + quad) * 4u, details[seen + quad]);
        }
    }
    // Доли точек по столбцам и строкам. Точек за краем нет, и их доли — нули.
    var columns: array<vec3f, 3>;
    var rows: array<vec3f, 3>;
    for (var tap = 0u; tap < 3u; tap++) {
        let near = at + i32(tap) - 1;
        columns[tap] = shares(at.x % 2 == 1, tap) * f32(near.x >= 0 && near.x < size.x);
        rows[tap] = shares(at.y % 2 == 1, tap) * f32(near.y >= 0 && near.y < size.y);
    }
    var seats: array<u32, 9>;
    for (var point = 0u; point < 9u; point++) {
        let near = at / 2 + vec2i(vec2u(point % 3u, point / 3u)) - 1;
        let inside = vec2u(clamp(near, vec2i(0), size / 2 - 1));
        seats[point] = smalls_start + (inside.y * (WIDTH / 2u) + inside.x) * SMALLS;
    }
    for (var quad = 0u; quad < SMALLS; quad++) {
        // Сначала складываем по строкам, потом по столбцам.
        var lines: array<mat3x4f, 3>;
        for (var row = 0u; row < 3u; row++) {
            let seen = mat3x4f(
                smalls[seats[row * 3u] + quad],
                smalls[seats[row * 3u + 1u] + quad],
                smalls[seats[row * 3u + 2u] + quad],
            );
            for (var tap = 0u; tap < 3u; tap++) { lines[tap][row] = seen * columns[tap]; }
        }
        for (var point = 0u; point < 9u; point++) {
            let seen = lines[point % 3u] * rows[point / 3u];
            sum += weigh(table + (point * INPUTS + DETAILS + quad) * 4u, seen);
        }
    }
    let to = result_start + (place * OUTPUTS + output) * 4u;
    for (var i = 0u; i < 4u; i++) { result[to + i] = activate(sum[i]); }
}
