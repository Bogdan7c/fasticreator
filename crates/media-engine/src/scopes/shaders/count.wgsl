// Раскладывает точки готового кадра по счётчикам.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> bins: array<atomic<u32>>;

struct Params {
    // Большой кадр считается не каждой точкой, а через `stride`.
    stride: u32,
    // Сколько посчитанных точек строки приходится на столбец волны. Поровну на каждый: иначе
    // на приборе проступила бы сетка.
    points_per_column: u32,
}
var<immediate> params: Params;

// Крайняя ступень восьми бит: дальше у кадра уже нет запаса.
const LAST_STEP = 1.5 / 255.0;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    let at = id.xy * params.stride;
    if at.x >= size.x || at.y >= size.y { return; }
    let color = clamp(textureLoad(picture, at, 0).rgb, vec3f(0.0), vec3f(1.0));
    let column = id.x / params.points_per_column;
    let levels = vec4u(vec4f(color, dot(color, LUMA)) * 255.0 + 0.5);
    for (var plane = 0u; plane < PLANES; plane++) {
        atomicAdd(&bins[wave_bin(plane, column, levels[plane])], 1u);
    }
    let tint = vec2u(clamp(chroma(color) + 0.5, vec2f(0.0), vec2f(1.0)) * TINT_STEPS + 0.5);
    atomicAdd(&bins[VECTOR + tint.y * LEVELS + tint.x], 1u);
    // Пересвет — когда упёрлись все три цвета: в одном красном деталь ещё жива.
    if min(color.r, min(color.g, color.b)) >= 1.0 - LAST_STEP {
        atomicAdd(&bins[MARKS + column], 1u);
    }
    if max(color.r, max(color.g, color.b)) <= LAST_STEP {
        atomicAdd(&bins[MARKS + COLUMNS + column], 1u);
    }
}
