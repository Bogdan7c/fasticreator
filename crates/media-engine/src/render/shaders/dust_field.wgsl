// Силуэт предмета в поле расстояний: до края в пикселях проекта, внутри — с минусом. По нему частица узнаёт, что
// коснулась предмета, где у него край и куда этот край движется.
//
// Поле хранит полосу вокруг края: дальше `BAND` ячеек расстояние одинаковое. Две ячейки лежат в одном слове.
struct Field {
    size: vec2u,
    // Первое слово этого поля в общем буфере.
    start: u32,
    // Сторона ячейки в пикселях проекта.
    cell: f32,
}

@group(0) @binding(0) var silhouette: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> rows: array<f32>;
@group(0) @binding(2) var<storage, read_write> fields: array<u32>;
var<immediate> field: Field;

const BAND = 12;
// То же число в `dust_step.wgsl`.
const HEADER = 8u;
const FAR = 1e4;

fn covered(at: vec2u) -> f32 { return textureLoad(silhouette, at, 0).a; }

fn own_row(at: vec2u) -> u32 { return at.y * field.size.x + at.x; }

// Итоги собирают плитками: площадь, суммы мест, рамка.
const TILE = 16u;
const NUMBERS = 8u;

fn tiles() -> vec2u { return (field.size + TILE - 1u) / TILE; }

// После расстояний лежат итоги плиток.
fn total(tile: u32) -> u32 { return field.size.x * field.size.y + tile * NUMBERS; }

var<workgroup> shares: array<f32, 256>;

// Расстояние вдоль строки до ближайшей точки другого рода, не дальше полосы. Знак говорит, какого рода своя.
@compute @workgroup_size(16, 16)
fn along_rows(
    @builtin(global_invocation_id) id: vec3u,
    @builtin(workgroup_id) tile: vec3u,
    @builtin(local_invocation_index) local: u32,
) {
    var share = 0.0;
    if all(id.xy < field.size) {
        share = covered(id.xy);
        let is_in = share >= 0.5;
        var near = FAR;
        for (var away = 1; away <= BAND && near == FAR; away++) {
            for (var side = -1; side <= 1; side += 2) {
                let x = i32(id.x) + away * side;
                if x < 0 || x >= i32(field.size.x) { continue; }
                if (covered(vec2u(u32(x), id.y)) >= 0.5) != is_in { near = f32(away); }
            }
        }
        rows[own_row(id.xy)] = select(near, -near, is_in);
    }
    shares[local] = share;
    workgroupBarrier();
    if local > 0u { return; }
    var area = 0.0;
    var middle = vec2f(0.0);
    var box = vec4f(FAR, FAR, -FAR, -FAR);
    for (var place = 0u; place < TILE * TILE; place++) {
        let own = shares[place];
        let at = vec2f(tile.xy * TILE + vec2u(place % TILE, place / TILE));
        area += own;
        middle += own * at;
        if own >= 0.5 { box = vec4f(min(box.xy, at), max(box.zw, at)); }
    }
    let out = total(tile.y * tiles().x + tile.x);
    rows[out] = area;
    rows[out + 1u] = middle.x;
    rows[out + 2u] = middle.y;
    rows[out + 3u] = box.x;
    rows[out + 4u] = box.y;
    rows[out + 5u] = box.z;
    rows[out + 6u] = box.w;
}

fn distance_at(x: u32, y: u32) -> f32 {
    let own = rows[own_row(vec2u(x, y))];
    let is_in = own < 0.0;
    var near = own * own;
    for (var away = 1; away <= BAND; away++) {
        // Дальше строки уже не ближе найденного.
        if f32(away * away) >= near { break; }
        for (var side = -1; side <= 1; side += 2) {
            let row = i32(y) + away * side;
            if row < 0 || row >= i32(field.size.y) { continue; }
            let other = rows[own_row(vec2u(x, u32(row)))];
            // Точка другого рода прямо над или под своей ближе всех в своей строке.
            let across = select(other, 0.0, (other < 0.0) != is_in);
            near = min(near, across * across + f32(away * away));
        }
    }
    var away = sqrt(near) - 0.5;
    let share = covered(vec2u(x, y));
    if away < 1.0 && share > 0.02 && share < 0.98 {
        // Ячейку пересекает сам край: сколько её закрыто, столько до него и осталось.
        return (0.5 - share) * field.cell;
    }
    away = min(away, f32(BAND));
    return select(away, -away, is_in) * field.cell;
}

@compute @workgroup_size(8, 8)
fn down_columns(@builtin(global_invocation_id) id: vec3u) {
    let x = id.x * 2u;
    if x >= field.size.x || id.y >= field.size.y { return; }
    let pair = vec2f(distance_at(x, id.y), distance_at(x + 1u, id.y));
    fields[field.start + HEADER + (id.y * field.size.x + x) / 2u] = pack2x16float(pair);
}

// Середина силуэта, его площадь и рамка. Всё — в ячейках.
@compute @workgroup_size(1)
fn sum_up() {
    var area = 0.0;
    var middle = vec2f(0.0);
    var box = vec4f(FAR, FAR, -FAR, -FAR);
    for (var tile = 0u; tile < tiles().x * tiles().y; tile++) {
        let own = total(tile);
        area += rows[own];
        middle += vec2f(rows[own + 1u], rows[own + 2u]);
        box = vec4f(
            min(box.xy, vec2f(rows[own + 3u], rows[own + 4u])),
            max(box.zw, vec2f(rows[own + 5u], rows[own + 6u])),
        );
    }
    let numbers = array<f32, 8>(middle.x / max(area, 1e-3), middle.y / max(area, 1e-3), area, 0.0, box.x, box.y, box.z, box.w);
    for (var place = 0u; place < HEADER; place++) { fields[field.start + place] = bitcast<u32>(numbers[place]); }
}
