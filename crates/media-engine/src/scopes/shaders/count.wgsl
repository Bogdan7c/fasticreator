// Раскладывает точки готового кадра по счётчикам.
@group(0) @binding(0) var picture: texture_2d<f32>;
// Где эта картинка светлая, там точки считаются.
@group(0) @binding(1) var within: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> bins: array<atomic<u32>>;

struct Params {
    // Большой кадр считается не каждой точкой, а через `stride`.
    stride: u32,
    // Сколько посчитанных точек строки приходится на столбец волны. Поровну на каждый: иначе
    // на приборе проступила бы сетка.
    points_per_column: u32,
    // 1 — считать только внутри `within`, 0 — весь кадр.
    is_limited: u32,
    unused: u32,
}
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    let at = id.xy * params.stride;
    if at.x >= size.x || at.y >= size.y { return; }
    if params.is_limited == 1u {
        let limits = textureDimensions(within);
        let place = vec2u((vec2f(at) + 0.5) / vec2f(size) * vec2f(limits));
        if dot(textureLoad(within, min(place, limits - 1u), 0).rgb, LUMA) < 0.5 { return; }
    }
    let color = clamp(textureLoad(picture, at, 0).rgb, vec3f(0.0), vec3f(1.0));
    let column = id.x / params.points_per_column;
    let levels = vec4u(vec4f(color, dot(color, LUMA)) * 255.0 + 0.5);
    for (var plane = 0u; plane < PLANES; plane++) {
        atomicAdd(&bins[wave_bin(plane, column, levels[plane])], 1u);
    }
    let tint = vec2u(clamp(chroma(color) + 0.5, vec2f(0.0), vec2f(1.0)) * TINT_STEPS + 0.5);
    atomicAdd(&bins[VECTOR + tint.y * LEVELS + tint.x], 1u);
    atomicAdd(&bins[MARKS + COLUMNS * 2u + column], 1u);
    // Пересвет — когда упёрлись все три цвета: в одном красном деталь ещё жива.
    if min(color.r, min(color.g, color.b)) >= 1.0 - LAST_STEP {
        atomicAdd(&bins[MARKS + column], 1u);
    }
    if max(color.r, max(color.g, color.b)) <= LAST_STEP {
        atomicAdd(&bins[MARKS + COLUMNS + column], 1u);
    }
}
