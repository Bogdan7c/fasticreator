// Тот же слой, но его унесла физика: место, где клип отпустили, известно процессору, а куда он с тех пор уехал — только
// видеокарте. Читается вместе с `inputs.wgsl`. slots[5] — половины сторон кадра в пикселях проекта и начало позы.
@group(0) @binding(3) var<storage, read> places: array<vec4f>;

struct Placed {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn place_ridden(@builtin(vertex_index) index: u32) -> Placed {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let uv = mix(params.slots[2].xy, params.slots[2].zw, corner);
    let point = vec3f(uv, 1.0);
    let at = vec2f(dot(params.slots[0].xyz, point), dot(params.slots[1].xyz, point));
    let depth = dot(params.slots[4].xyz, point);
    // Ось Y кадра смотрит вниз, а холста — вверх.
    let half = params.slots[5].xy * vec2f(1.0, -1.0);
    let head = u32(params.slots[5].z);
    let carried = ridden(at * half, depth, places[head], places[head + 1u]) / half;
    return Placed(vec4f(carried, 0.0, depth), uv);
}

@fragment
fn composite_ridden(input: Placed) -> @location(0) vec4f {
    return textureSample(first_input, linear_sampler, input.uv) * params.slots[3].x;
}
