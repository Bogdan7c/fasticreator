// Картинка сквозь рябь: склон волны сдвигает то, что под ним, и ловит свет.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var field: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> kind: WaveLook;

fn led(rows: array<vec4f, 3>, at: vec2f) -> vec3f {
    let whole = vec3f(at, 1.0);
    return vec3f(dot(rows[0].xyz, whole), dot(rows[1].xyz, whole), dot(rows[2].xyz, whole));
}

// Насколько точка кадра под берегом: ноль — открытая вода.
fn banked(frame: vec2f) -> f32 {
    let uv = (frame - kind.pond.xy) / kind.pond.zw;
    return smoothstep(0.1, 0.6, textureSampleLevel(field, linear_sampler, uv, 0.0).y);
}

@fragment
fn wave_face(input: Fragment) -> @location(0) vec4f {
    let untouched = textureSampleLevel(picture, linear_sampler, input.uv, 0.0);
    let place = led(kind.to_frame, input.uv);
    // За горизонтом наклонённой картинки воды нет.
    if place.z <= 0.0 { return untouched; }
    let frame = place.xy / place.z;
    let uv = (frame - kind.pond.xy) / kind.pond.zw;
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return untouched; }
    let step_ = 1.0 / vec2f(kind.grid.xy);
    let slope = vec2f(
        curved(field, uv + vec2f(step_.x, 0.0)).x - curved(field, uv - vec2f(step_.x, 0.0)).x,
        curved(field, uv + vec2f(0.0, step_.y)).x - curved(field, uv - vec2f(0.0, step_.y)).x,
    ) / (2.0 * kind.sizes.y);
    if all(abs(slope) < vec2f(1e-4)) { return untouched; }
    // Пологую волну видно, а крутая картинку не рвёт и не слепит: чем круче склон, тем меньше прибавляет каждый градус.
    let soft = slope / (1.0 + length(slope) * STEEP);
    // Предмет не под водой: его точки волна наружу не вытаскивает и сами их не трогает.
    let shift = soft * kind.sizes.z;
    let own = banked(frame);
    let taken = max(own, max(banked(frame + shift), banked(frame + shift * 0.5)));
    let back = led(kind.to_picture, frame + shift * (1.0 - taken));
    if back.z <= 0.0 { return untouched; }
    var color = textureSampleLevel(picture, linear_sampler, clamp(back.xy / back.z, vec2f(0.0), vec2f(1.0)), 0.0);
    // Склон к свету блестит, склон от света темнее.
    let faces = -dot(soft, TO_LIGHT) * STEEP * (1.0 - own);
    let shine = kind.sizes.w;
    let glint = pow(max(faces, 0.0), 2.0) * shine * 0.3;
    color = vec4f(color.rgb * max(1.0 + 0.35 * shine * faces, 0.0) + vec3f(glint * color.a), color.a);
    return color;
}
