// Собирает векторскоп по направлениям: сколько точек смотрит в каждую сторону и насколько они насыщены.
@group(0) @binding(0) var<storage, read_write> bins: array<atomic<u32>>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= LEVELS || id.y >= LEVELS { return; }
    let points = atomicLoad(&bins[VECTOR + id.y * LEVELS + id.x]);
    if points == 0u { return; }
    let middle = f32(TINT_STEPS) / 2.0;
    let tint = (vec2f(id.xy) - middle) / TINT_STEPS;
    let saturation = length(tint);
    // Ближе одного шага к середине направления у цвета нет.
    if saturation * TINT_STEPS < 1.0 {
        atomicAdd(&bins[NEUTRAL], points);
        return;
    }
    let turn = fract(atan2(tint.y, tint.x) / TURN + 1.0);
    let sector = min(u32(turn * f32(SECTOR_COUNT)), SECTOR_COUNT - 1u);
    let first = SECTORS + sector * SECTOR_NUMBERS;
    let scaled = u32(saturation * SATURATION_SCALE + 0.5);
    atomicAdd(&bins[first], points);
    atomicAdd(&bins[first + 1u], points * scaled);
    atomicMax(&bins[first + 2u], scaled);
}
