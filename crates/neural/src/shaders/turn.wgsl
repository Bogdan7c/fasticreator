// Поворот пар чисел на угол, который зависит от места.
fn turned(pair: vec2f, turn: vec2f) -> vec2f {
    return vec2f(pair.x * turn.x - pair.y * turn.y, pair.x * turn.y + pair.y * turn.x);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let lane = id.x % LANES;
    let at = seat(id.x / LANES);
    var part = source[source_start + id.x];
    if at.z != 0u {
        // Первая половина пар поворачивается по одной оси, вторая по другой.
        let along = select(at.x, at.y, lane >= LANES / 2u);
        let by = along * LANES + lane % (LANES / 2u) * 2u;
        part = vec4f(turned(part.xy, turns[by]), turned(part.zw, turns[by + 1u]));
    }
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = part[i]; }
}
