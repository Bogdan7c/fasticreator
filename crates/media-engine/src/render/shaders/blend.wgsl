// Наложение слоя на холст под ним. Слой уже стоит на своём месте. slots[0]: режим, режим,
// в который он переходит, и доля второго — на переходе между клипами с разными режимами.
fn blended(below: vec4f, layer: vec4f, mode: f32) -> vec4f {
    // Где под слоем пусто, смешивать не с чем: там он виден как есть.
    let overlap = layer.a * below.a * blend_colors(straight(below), straight(layer), mode);
    let color = layer.rgb * (1.0 - below.a) + below.rgb * (1.0 - layer.a) + overlap;
    return vec4f(color, layer.a + below.a * (1.0 - layer.a));
}

@fragment
fn blend(input: Fragment) -> @location(0) vec4f {
    let below = look(first_input, input.uv);
    let layer = look(second_input, input.uv);
    let modes = params.slots[0];
    let first = blended(below, layer, modes.x);
    if modes.z == 0.0 { return first; }
    return mix(first, blended(below, layer, modes.y), modes.z);
}
