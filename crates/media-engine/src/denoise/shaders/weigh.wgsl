// Доверие соседям: похожей клетке — полное, непохожей — никакого. Непохожесть усредняется с клетками вокруг.
@group(0) @binding(0) var<storage, read> apart: array<f32>;
@group(0) @binding(1) var<storage, read_write> trust: array<f32>;

struct Round { caution: f32, present: u32 }
var<immediate> round: Round;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= CELLS) { return; }
    for (var i = 0u; i < NEAR; i++) {
        var sum = 0.0;
        for (var j = 0; j < 9; j++) {
            let at = vec2u(clamp(vec2i(id.xy) + vec2i(j % 3, j / 3) - 1, vec2i(0), vec2i(CELLS) - 1));
            sum += apart[(at.y * CELLS.x + at.x) * NEAR + i];
        }
        let share = exp(-round.caution * max(sum / 9.0 - 1.0, 0.0));
        let is_present = (round.present >> i) & 1u;
        trust[(id.y * CELLS.x + id.x) * NEAR + i] = share * f32(is_present);
    }
}
