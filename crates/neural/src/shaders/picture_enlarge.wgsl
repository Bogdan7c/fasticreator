// Плавное увеличение картинки: точка ответа складывается из четырёх ближних точек входа. Крайние точки совпадают
// с крайними, поэтому за край смотреть не приходится.
fn seen(at: vec2u, lane: u32) -> vec4f {
    return source[source_start + (at.y * FROM.x + at.x) * LANES + lane];
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let lane = id.x % LANES;
    let place = id.x / LANES;
    let last = FROM - 1u;
    let at = vec2f(vec2u(place % WIDTH, place / WIDTH)) * STEP;
    let corner = min(vec2u(at), last);
    let rest = at - vec2f(corner);
    let next = min(corner + 1u, last);
    let above = mix(seen(corner, lane), seen(vec2u(next.x, corner.y), lane), rest.x);
    let below = mix(seen(vec2u(corner.x, next.y), lane), seen(next, lane), rest.x);
    let answer = mix(above, below, rest.y);
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = answer[i]; }
}
