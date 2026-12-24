// Складывает кадр с тем, что совпало у соседей. Четвёртое число — какая доля шума осталась.
fn trust_at(corner: array<u32, 4>, shares: vec4f, i: u32) -> f32 {
    return trust[corner[0] + i] * shares.x + trust[corner[1] + i] * shares.y
        + trust[corner[2] + i] * shares.z + trust[corner[3] + i] * shares.w;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= SIZE) { return; }
    let at = id.xy;
    let place = clamp((vec2f(at) + 0.5) / 4.0 - 0.5, vec2f(0.0), vec2f(CELLS - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, CELLS - 1u);
    let past = place - vec2f(low);
    let corner = array<u32, 4>((low.y * CELLS.x + low.x) * NEAR, (low.y * CELLS.x + high.x) * NEAR,
        (high.y * CELLS.x + low.x) * NEAR, (high.y * CELLS.x + high.x) * NEAR);
    let shares = vec4f((1.0 - past.x) * (1.0 - past.y), past.x * (1.0 - past.y), (1.0 - past.x) * past.y, past.x * past.y);
    var sum = textureLoad(picture, at, 0).rgb;
    var whole = 1.0;
    var squares = 1.0;
    // Соседи
    let ycc = to_ycc(unpacked(sum / whole));
    merged[at.y * SIZE.x + at.x] = vec2u(pack2x16float(ycc.xy), pack2x16float(vec2f(ycc.z, squares / (whole * whole))));
}
