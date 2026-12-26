// Поверхность вещества: край проходит там, где поле переваливает через порог.
@group(0) @binding(0) var heap: texture_2d<f32>;
@group(0) @binding(1) var smoothed: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> kind: Look;

// Насколько здесь есть вещество: ровное поле закрывает щели, само поле держит тонкие струи, а одинокой капле хватает её
// собственного пятна.
// У края кадра вещество лежит на нём, а до самого края крупинки не доходят: там продолжают то, что рядом.
fn inside(uv: vec2f) -> vec2f {
    let margin = 0.8 * kind.light.w / (kind.canvas.xy * 2.0);
    return clamp(uv, margin, 1.0 - margin);
}

fn level_at(place: vec2f) -> f32 {
    let uv = inside(place);
    let own = curved(heap, uv);
    let even = curved(smoothed, uv).x;
    return max(max(even, own.x * 0.65), own.z);
}

@fragment
fn face(input: Fragment) -> @location(0) vec4f {
    let level = level_at(input.uv);
    if level < EDGE * 0.05 { return vec4f(0.0); }
    let texel = 1.0 / (kind.canvas.xy * 2.0 * kind.canvas.z);
    let across = level_at(input.uv + vec2f(texel.x, 0.0)) - level_at(input.uv - vec2f(texel.x, 0.0));
    let down = level_at(input.uv + vec2f(0.0, texel.y)) - level_at(input.uv - vec2f(0.0, texel.y));
    // На сколько поле меняется за точку холста: край шириной в точку, какой бы крутой он ни был.
    let steep = max(length(vec2f(across, down)) * 0.5, 1e-5);
    let cover = clamp((level - EDGE) / steep + 0.5, 0.0, 1.0);
    if cover <= 0.0 { return vec4f(0.0); }
    // Наклон поверхности за клетку: у края она круто уходит вниз, а внутри почти плоская. Свет падает слева сверху.
    let cell = kind.light.w * kind.canvas.z;
    let reach = texel * cell * 0.5;
    let field = curved(smoothed, input.uv);
    let tilt = vec2f(
        curved(smoothed, input.uv - vec2f(reach.x, 0.0)).x - curved(smoothed, input.uv + vec2f(reach.x, 0.0)).x,
        curved(smoothed, input.uv - vec2f(0.0, reach.y)).x - curved(smoothed, input.uv + vec2f(0.0, reach.y)).x,
    );
    let lit = dot(tilt, normalize(vec2f(-0.5, -0.85)));
    // Мельче трёх точек клетка — и блику негде поместиться.
    let has_room = smoothstep(1.0, 3.0, cell);
    let bright = smoothstep(0.15, 0.6, lit) * has_room;
    let dim = smoothstep(0.1, 0.6, -lit);
    var color = kind.color.rgb;
    color = mix(color, vec3f(1.0), bright * kind.light.x * 0.75) * (1.0 - dim * kind.light.x * 0.35);
    // Белеет быстрая вода, в которой есть воздух: ровная струя остаётся прозрачной.
    let airy = 1.0 - smoothstep(0.35, 0.75, field.x);
    let foam = clamp(field.y / max(field.x, 1e-4) * 2.0, 0.0, 1.0) * airy * kind.light.y;
    color = mix(color, vec3f(1.0), foam);
    let alpha = cover * kind.color.a;
    return vec4f(color * alpha, alpha);
}
