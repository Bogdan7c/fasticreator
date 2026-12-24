// Подсказка для сети по грубой форме: клетка точно внутри предмета, точно снаружи или её надо разобрать.
// Ответ — по шестнадцать клеток в числе.
@group(0) @binding(0) var<storage, read> rough: array<f32>;
@group(0) @binding(1) var<storage, read> distances: array<f32>;
// Что велел человек, теми же парами разрядов: ноль — ничего, иначе ответ для клетки уже готов.
@group(0) @binding(2) var<storage, read> orders: array<u32>;
@group(0) @binding(3) var<storage, read_write> cells: array<u32>;

struct Params {
    // Половина ширины полосы в клетках: по горизонтали и по вертикали.
    reach: vec2f,
    // Бывают ли внутри предмета просветы: 0 или 1.
    has_gaps: f32,
}
var<immediate> params: Params;

// Середина шкалы трекера — ноль, края — ±127,5. С этой доли он уверен, что это предмет: 95 из 100.
const SURE = 115.0;
// Сердцевине тонкой части хватает и 85 из 100.
const CORE = 89.0;
// Сердцевина — внутренняя половина части.
const DEEP = 0.5;
// Тоньше этого, в клетках, — уже прядь, а не рука: сердцевины у неё нет.
const THINNEST = 1.5;

const OPEN = 1u;
const OBJECT = 2u;
const NOTHING = 0u;
// Приказ «здесь фон»: ноль занят под «приказа нет».
const GROUND_ORDER = 3u;

// Самое большое расстояние до края по соседству: половина толщины той части предмета, где стоит клетка.
fn thickness(at: vec2i) -> f32 {
    let reach = vec2i(ceil(params.reach));
    var most = 0.0;
    for (var y = -reach.y; y <= reach.y; y++) {
        for (var x = -reach.x; x <= reach.x; x++) {
            let other = at + vec2i(x, y);
            if any(other < vec2i(0)) || any(other >= vec2i(i32(SIDE))) { continue; }
            let place = u32(other.y) * SIDE + u32(other.x);
            if rough[place] > 0.0 { most = max(most, distances[place]); }
        }
    }
    return most;
}

fn state(place: u32) -> u32 {
    let order = orders[place / 16u] >> (place % 16u * 2u) & 3u;
    if order == GROUND_ORDER { return NOTHING; }
    if order != 0u { return order; }
    let share = rough[place];
    let far = distances[place];
    // Сомнения снаружи не считаются: трекер на каплю сомневается в любой траве рядом с котом.
    if far >= 1.0 && share <= 0.0 { return NOTHING; }
    if far >= 1.0 && (share >= SURE || params.has_gaps == 0.0) { return OBJECT; }
    // Рука или палец тоньше полосы: без сердцевины сеть не узнала бы в них предмет и стёрла бы.
    if share >= CORE {
        let half = thickness(vec2i(vec2u(place % SIDE, place / SIDE)));
        let is_solid = half * min(params.reach.x, params.reach.y) >= THINNEST;
        if is_solid && half < 1.0 && far >= half * DEEP { return OBJECT; }
    }
    return OPEN;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE / 16u { return; }
    var word = 0u;
    for (var i = 0u; i < 16u; i++) { word |= state(id.x * 16u + i) << (i * 2u); }
    cells[id.x] = word;
}
