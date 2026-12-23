// Наложение картинки на холст. slots[0..1] — перевод uv картинки в координаты холста (-1..1),
// умноженные на глубину из slots[4]: по ней видеокарта сама рисует перспективу. slots[2] — видимая часть картинки после кадрирования, slots[3] — непрозрачность,
// ширина и высота холста: по ним находится место в маске.
struct Placed {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn place(@builtin(vertex_index) index: u32) -> Placed {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let uv = mix(params.slots[2].xy, params.slots[2].zw, corner);
    let point = vec3f(uv, 1.0);
    let x = dot(params.slots[0].xyz, point);
    let y = dot(params.slots[1].xyz, point);
    return Placed(vec4f(x, y, 0.0, dot(params.slots[4].xyz, point)), uv);
}

fn layer_color(uv: vec2f) -> vec4f {
    return textureSample(first_input, linear_sampler, uv) * params.slots[3].x;
}

@fragment
fn composite(input: Placed) -> @location(0) vec4f { return layer_color(input.uv); }

@fragment
fn composite_masked(input: Placed) -> @location(0) vec4f {
    // Маска нарисована во весь холст, поэтому край у неё чёткий и на увеличенной картинке.
    let visible = look(second_input, input.position.xy / params.slots[3].yz).r;
    return layer_color(input.uv) * visible;
}
