// Среднее точек того же кадра, у которых похожи окрестности. Всё, что нужно группе, читается один раз, а
// непохожесть окрестностей складывается из общих разностей.
@group(0) @binding(0) var<storage, read> points: array<vec2u>;
@group(0) @binding(1) var<storage, read> spread: array<vec2u>;
@group(0) @binding(2) var<storage, read_write> cleaned: array<u32>;

const REACH = 4i;
const SIDE = 18i;
const PATCH = 10i;
var<workgroup> around: array<vec3f, 324>;
var<workgroup> differ: array<f32, 100>;

fn point_at(at: vec2i) -> vec3f {
    let place = vec2u(clamp(at, vec2i(0), vec2i(AREA) - 1));
    let point = points[place.y * AREA.x + place.x];
    return vec3f(unpack2x16float(point.x), unpack2x16float(point.y).x);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_id) local: vec3u, @builtin(local_invocation_index) index: u32) {
    let corner = vec2i(group.xy * 8u) - REACH - 1;
    for (var i = i32(index); i < SIDE * SIDE; i += 64) { around[i] = point_at(corner + vec2i(i % SIDE, i / SIDE)); }
    workgroupBarrier();
    let at = group.xy * 8u + local.xy;
    // Разности складывают в общих клетках, поэтому шум берётся один на группу: рядом он меняется плавно.
    let middle = min(group.xy * 8u + 4u, AREA - 1u);
    let near = spread[middle.y * AREA.x + middle.x];
    let common_noise = max(vec3f(unpack2x16float(near.x), unpack2x16float(near.y).x), vec3f(1e-4));
    let scale = 1.0 / (6.0 * common_noise * common_noise);
    let own = vec2i(local.xy);
    let center = (own.y + REACH + 1) * SIDE + own.x + REACH + 1;
    var sum = around[center].CHANNELS;
    var whole = 1.0;
    for (var y = -REACH; y <= REACH; y++) {
        for (var x = -REACH; x <= REACH; x++) {
            if (x == 0 && y == 0) || SKIPPED { continue; }
            for (var i = i32(index); i < PATCH * PATCH; i += 64) {
                let place = (i / PATCH + REACH) * SIDE + i % PATCH + REACH;
                let away = around[place] - around[place + y * SIDE + x];
                differ[i] = dot(away * away, scale);
            }
            workgroupBarrier();
            var apart = 0.0;
            for (var i = 0; i < 9; i++) {
                let side = vec2i(i % 3, i / 3);
                let weight = f32((2 - abs(side.x - 1)) * (2 - abs(side.y - 1))) / 16.0;
                apart += differ[(own.y + side.y) * PATCH + own.x + side.x] * weight;
            }
            let share = exp(-max(apart - 1.0, 0.0) / (SOFTNESS * SOFTNESS));
            sum += around[center + y * SIDE + x].CHANNELS * share;
            whole += share;
            workgroupBarrier();
        }
    }
    if any(at >= AREA) { return; }
    cleaned[at.y * AREA.x + at.x] = pack2x16float(vec2f(sum / whole));
}
