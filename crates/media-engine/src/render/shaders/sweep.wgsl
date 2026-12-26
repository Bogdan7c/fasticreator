// Слой, который за время кадра успел сдвинуться. Каждое его место накладывается на холст как
// обычный слой, и готовые картинки складываются в свете: так их сложила бы камера. В сигнале
// экрана след белых букв на тёмном вышел бы тусклым.
const MOST_STANDS = 128u;

struct Stand {
    // Точка холста в пикселях → uv картинки, умноженная на глубину из третьей строки.
    // Последнее число первой строки: 1 — слой в этот миг уже ведёт физика.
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
    // Два последних числа: сколько мест в одной позе тела и пикселей холста в пикселе проекта; без тела — нули.
    layer: vec4f,
    // Где в позе стоит тело клипа и с какой позы начинает этот проход.
    ride: vec4f,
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
// Позы тела, с которым слой едет: по одной на каждое место.
@group(0) @binding(7) var<storage, read> places: array<vec4f>;

fn head_of(index: u32) -> u32 { return (u32(sweep.ride.y) + index) * u32(sweep.layer.z) + u32(sweep.ride.x); }

struct SweptFragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) bounds: vec4f,
}

fn inverse_rows(a: vec3f, b: vec3f, c: vec3f) -> mat3x3f {
    // Строки обратной матрицы — векторные произведения столбцов исходной, делённые на её определитель.
    let m = transpose(mat3x3f(a, b, c));
    let x = cross(m[1], m[2]);
    let y = cross(m[2], m[0]);
    let z = cross(m[0], m[1]);
    return transpose(mat3x3f(x, y, z)) * (1.0 / dot(m[0], x));
}

// Где слой побывал, процессор знает, только пока его не ведёт физика: иначе прямоугольник считается здесь, один раз
// на проход.
fn swept_bounds() -> vec4f {
    if sweep.layer.z < 0.5 { return sweep.bounds; }
    let output = vec2f(textureDimensions(ground));
    var low = vec2f(1e9);
    var high = vec2f(-1e9);
    for (var index = 0u; index < u32(sweep.counts.x); index++) {
        let stand = sweep.stands[index];
        if all(stand.visible == vec4f(0.0)) { continue; }
        let back = inverse_rows(stand.to_u.xyz, stand.to_v.xyz, stand.to_depth.xyz);
        for (var corner = 0u; corner < 4u; corner++) {
            let uv = mix(stand.visible.xy, stand.visible.zw, vec2f(f32(corner & 1u), f32(corner >> 1u)));
            let found = back * vec3f(uv, 1.0);
            // Наклонённый слой уходит за горизонт: где он кончается, не сказать.
            if found.z <= 0.0 { return vec4f(0.0, 0.0, output); }
            var at = found.xy / found.z;
            if stand.to_u.w > 0.5 {
                let head = head_of(index);
                let own = (at - output / 2.0) / sweep.layer.w;
                at = ridden(own, 1.0, places[head], places[head + 1u]) * sweep.layer.w + output / 2.0;
            }
            low = min(low, at);
            high = max(high, at);
        }
    }
    return vec4f(low - 1.0, high + 1.0);
}

@vertex
fn place_sweep(@builtin(vertex_index) index: u32) -> SweptFragment {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return SweptFragment(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv, swept_bounds());
}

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
fn sweep_layer(input: SweptFragment) -> @location(0) vec4f {
    let pixel = vec2i(input.position.xy);
    let at = input.position.xy;
    let below = textureLoad(ground, pixel, 0);
    let is_first = sweep.counts.z > 0.5;
    let is_last = sweep.counts.w > 0.5;
    if any(at < input.bounds.xy) || any(at > input.bounds.zw) {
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
        let stand = sweep.stands[index];
        var own = point;
        if stand.to_u.w > 0.5 {
            let head = head_of(index);
            let output = vec2f(textureDimensions(ground));
            let shown = (at - output / 2.0) / sweep.layer.w;
            own = vec3f(unridden(shown, places[head], places[head + 1u]) * sweep.layer.w + output / 2.0, 1.0);
        }
        let layer = layer_at(stand, own, (masks & 1u) != 0u) * visible;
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
