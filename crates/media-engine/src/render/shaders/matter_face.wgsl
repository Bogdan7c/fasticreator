// Поверхность вещества: край проходит там, где поле переваливает через порог.
@group(0) @binding(0) var heap: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> kind: Look;

// Поле мельче холста: без сглаживания третьей степени на крае видны были бы его точки.
fn smooth_heap(uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(heap));
    let at = uv * size - 0.5;
    let base = floor(at);
    let part = at - base;
    let one = part * part * (3.0 - 2.0 * part);
    // Кубический B-сплайн четырьмя обычными выборками.
    let w0 = (1.0 - part) * (1.0 - part) * (1.0 - part) / 6.0;
    let w1 = (4.0 - 6.0 * part * part + 3.0 * part * part * part) / 6.0;
    let w2 = (1.0 + 3.0 * part + 3.0 * part * part - 3.0 * part * part * part) / 6.0;
    let w3 = part * part * part / 6.0;
    let low = w0 + w1;
    let high = w2 + w3;
    let first = (base - 0.5 + w1 / low + 0.0) / size;
    let second = (base + 1.5 + w3 / high) / size;
    let top = mix(sampled(vec2f(second.x, first.y)), sampled(first), low.x);
    let bottom = mix(sampled(second), sampled(vec2f(first.x, second.y)), low.x);
    return mix(bottom, top, low.y);
}

// Поле вместе с одинокими каплями.
fn field_at(uv: vec2f) -> vec2f {
    let own = smooth_heap(uv);
    return vec2f(max(own.x, own.z), own.y / max(own.x, 1e-4));
}

fn sampled(uv: vec2f) -> vec4f { return textureSampleLevel(heap, linear_sampler, uv, 0.0); }

@fragment
fn face(input: Fragment) -> @location(0) vec4f {
    let field = field_at(input.uv);
    if field.x < EDGE * 0.05 { return vec4f(0.0); }
    let texel = 1.0 / (kind.canvas.xy * 2.0 * kind.canvas.z);
    let across = field_at(input.uv + vec2f(texel.x, 0.0)).x - field_at(input.uv - vec2f(texel.x, 0.0)).x;
    let down = field_at(input.uv + vec2f(0.0, texel.y)).x - field_at(input.uv - vec2f(0.0, texel.y)).x;
    // На сколько поле меняется за точку холста: край шириной в точку, какой бы крутой он ни был.
    let slope = vec2f(across, down) * 0.5;
    let steep = max(length(slope), 1e-5);
    let cover = clamp((field.x - EDGE) / steep + 0.5, 0.0, 1.0);
    if cover <= 0.0 { return vec4f(0.0); }
    var color = kind.color.rgb;
    // Чем ближе к краю, тем круче поверхность: свет падает слева сверху.
    let cell = kind.light.w * kind.canvas.z;
    let rounded = 1.0 - smoothstep(EDGE, 0.95, field.x);
    let lit = dot(-slope / steep, normalize(vec2f(-0.5, -0.85)));
    let bright = rounded * smoothstep(0.1, 1.0, lit) * smoothstep(1.0, 3.0, cell);
    let dim = rounded * smoothstep(0.0, 1.0, -lit);
    color = mix(color, vec3f(1.0), bright * kind.light.x * 0.75) * (1.0 - dim * kind.light.x * 0.35);
    let foam = clamp(field.y * 1.6, 0.0, 1.0) * kind.light.y;
    color = mix(color, vec3f(1.0), foam * 0.8);
    let alpha = cover * kind.color.a;
    return vec4f(color * alpha, alpha);
}
