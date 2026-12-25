// Слой, который за время кадра успел сдвинуться. Каждое его место накладывается на холст как
// обычный слой, и готовые картинки складываются в свете: так их сложила бы камера. В сигнале
// экрана след белых букв на тёмном вышел бы тусклым.
const MOST_STANDS = 128u;

struct Stand {
    // Точка холста в пикселях → uv картинки, умноженная на глубину из третьей строки.
    to_u: vec4f,
    to_v: vec4f,
    to_depth: vec4f,
    // Видимая часть картинки: левый верхний и правый нижний углы.
    visible: vec4f,
}

struct Sweep {
    // Где слой побывал, в пикселях холста.
    bounds: vec4f,
    // Сколько мест в этом проходе, доля одного места, первый ли проход и последний ли.
    counts: vec4f,
    // Режим, режим, в который он переходит, доля второго; маски: 1 — на картинке, 2 — на холсте.
    modes: vec4f,
    // Непрозрачность слоя; 1 — под пустым холстом чёрный экран.
    layer: vec4f,
    stands: array<Stand, MOST_STANDS>,
}

// Холст под слоем и то, что накопили прошлые проходы, в свете.
@group(0) @binding(0) var ground: texture_2d<f32>;
@group(0) @binding(1) var summed: texture_2d<f32>;
@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(3) var own_mask: texture_2d<f32>;
@group(0) @binding(4) var canvas_mask: texture_2d<f32>;
@group(0) @binding(5) var linear_sampler: sampler;
@group(0) @binding(6) var<storage, read> sweep: Sweep;

// Свет, который увидит зритель. Над чёрным экраном полупрозрачный цвет — это просто цвет темнее, и
// след на пустом холсте так же ярок, как на чёрной картинке. Если же холст ещё ляжет на другую
// картинку, свет считается без неё: точнее не узнать.
fn as_light(color: vec4f) -> vec4f {
    if sweep.layer.y > 0.5 { return vec4f(decode(color.rgb), color.a); }
    return premultiplied(decode(straight(color)), color.a);
}
fn as_signal(light: vec4f) -> vec4f {
    if sweep.layer.y > 0.5 {
        let shown = encode(light.rgb);
        // Цвет не бывает ярче своей непрозрачности.
        return vec4f(shown, clamp(max(max(shown.r, shown.g), shown.b), light.a, 1.0));
    }
    return premultiplied(encode(straight(light)), light.a);
}

// То же наложение, что в `blend.wgsl`.
fn laid(below: vec4f, layer: vec4f, mode: f32) -> vec4f {
    let overlap = layer.a * below.a * blend_colors(straight(below), straight(layer), mode);
    let color = layer.rgb * (1.0 - below.a) + below.rgb * (1.0 - layer.a) + overlap;
    return vec4f(color, layer.a + below.a * (1.0 - layer.a));
}

fn layer_at(stand: Stand, point: vec3f, has_mask: bool) -> vec4f {
    let depth = dot(stand.to_depth.xyz, point);
    // За горизонтом наклонённого слоя нет.
    if depth <= 0.0 { return vec4f(0.0); }
    let uv = vec2f(dot(stand.to_u.xyz, point), dot(stand.to_v.xyz, point)) / depth;
    if any(uv < stand.visible.xy) || any(uv > stand.visible.zw) { return vec4f(0.0); }
    var layer = look(picture, uv) * sweep.layer.x;
    if has_mask { layer *= look(own_mask, uv).r; }
    return layer;
}

// Копится не сам цвет, а то, насколько слой изменил свет под собой: где он не побывал, выходит ровно
// ноль, и точка остаётся какой была до последнего бита.
@fragment
fn sweep_layer(input: Fragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let at = input.position.xy;
    let below = textureLoad(ground, pixel, 0);
    let is_first = sweep.counts.z > 0.5;
    let is_last = sweep.counts.w > 0.5;
    if any(at < sweep.bounds.xy) || any(at > sweep.bounds.zw) {
        return select(vec4f(0.0), below, is_last);
    }
    let masks = u32(sweep.modes.w);
    var visible = 1.0;
    if (masks & 2u) != 0u { visible = look(canvas_mask, input.uv).r; }
    let point = vec3f(at, 1.0);
    let under = as_light(below);
    var change = vec4f(0.0);
    let count = u32(sweep.counts.x);
    for (var index = 0u; index < count; index++) {
        let layer = layer_at(sweep.stands[index], point, (masks & 1u) != 0u) * visible;
        // Здесь слоя в этот миг нет: видно то, что под ним.
        if layer.a <= 0.0 { continue; }
        var shown = laid(below, layer, sweep.modes.x);
        if sweep.modes.z > 0.0 { shown = mix(shown, laid(below, layer, sweep.modes.y), sweep.modes.z); }
        change += (as_light(shown) - under) * sweep.counts.y;
    }
    if !is_first { change += textureLoad(summed, pixel, 0); }
    if !is_last { return change; }
    if all(change == vec4f(0.0)) { return below; }
    return as_signal(max(under + change, vec4f(0.0)));
}
