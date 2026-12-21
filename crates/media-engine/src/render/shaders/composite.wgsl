// Наложение картинки на холст. slots[0..1] — перевод uv картинки в координаты холста (-1..1),
// slots[2] — видимая часть картинки после кадрирования, slots[3].x — непрозрачность.
struct Placed {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn place(@builtin(vertex_index) index: u32) -> Placed {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let uv = mix(params.slots[2].xy, params.slots[2].zw, corner);
    let point = vec3f(uv, 1.0);
    return Placed(vec4f(dot(params.slots[0].xyz, point), dot(params.slots[1].xyz, point), 0.0, 1.0), uv);
}

@fragment
fn composite(input: Placed) -> @location(0) vec4f {
    return textureSample(first_input, linear_sampler, input.uv) * params.slots[3].x;
}
