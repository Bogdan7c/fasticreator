// Маска всего кадра байтами, по четыре точки в числе: у края — то, что сказала сеть, в остальных местах —
// сама подсказка.
@group(0) @binding(0) var<storage, read> sums: array<vec2f>;
@group(0) @binding(1) var<storage, read> cells: array<u32>;
@group(0) @binding(2) var<storage, read_write> matte: array<u32>;

fn share(at: vec2u) -> f32 {
    let known = hint(at);
    let sum = sums[at.y * WIDTH + at.x];
    let is_open = known == 0.5 && sum.y > 0.0;
    return select(known, clamp(sum.x / max(sum.y, 1e-6), 0.0, 1.0), is_open);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= ROW || id.y >= HEIGHT { return; }
    var word = 0u;
    for (var i = 0u; i < 4u; i++) {
        let x = id.x * 4u + i;
        if x < WIDTH { word |= u32(round(share(vec2u(x, id.y)) * 255.0)) << (i * 8u); }
    }
    matte[id.y * ROW + id.x] = word;
}
