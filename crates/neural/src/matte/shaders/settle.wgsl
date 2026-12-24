// Маска всего кадра: у края — то, что сказала сеть, в остальных местах — сама подсказка.
@group(0) @binding(0) var<storage, read> sums: array<vec2f>;
@group(0) @binding(1) var<storage, read> cells: array<u32>;
@group(0) @binding(2) var<storage, read_write> matte: array<f32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(WIDTH, HEIGHT)) { return; }
    let place = id.y * WIDTH + id.x;
    let known = hint(id.xy);
    let sum = sums[place];
    let is_open = known == 0.5 && sum.y > 0.0;
    matte[place] = select(known, clamp(sum.x / max(sum.y, 1e-6), 0.0, 1.0), is_open);
}
