// Ответ прошлого блока между его точками. `place` — в точках этого ответа, за краем тянется крайняя.
fn rough_at(place: vec2f, quad: u32) -> vec4f {
    let last = vec2f(f32(ROUGH_WIDTH), f32(ROUGH_HEIGHT)) - 1.0;
    let near = clamp(place, vec2f(0.0), last);
    let low = vec2u(near);
    let high = min(low + 1u, vec2u(ROUGH_WIDTH, ROUGH_HEIGHT) - 1u);
    let past = near - vec2f(low);
    let rows = vec2u(low.y, high.y) * ROUGH_WIDTH;
    let at = rough_start + quad;
    return mix(
        mix(rough[at + (rows.x + low.x) * ROUGH_QUADS], rough[at + (rows.x + high.x) * ROUGH_QUADS], past.x),
        mix(rough[at + (rows.y + low.x) * ROUGH_QUADS], rough[at + (rows.y + high.x) * ROUGH_QUADS], past.x),
        past.y);
}
