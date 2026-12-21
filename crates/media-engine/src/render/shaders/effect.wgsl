// Один эффект за проход. slots[0].x — номер эффекта (см. EffectPass в effects.rs),
// slots[0].zw — размер пикселя в uv, slots[1..] — параметры эффекта.
const COLOR = 0u; const TINT = 1u; const VIGNETTE = 2u; const BLUR = 3u; const SHARPEN = 4u;
const DENOISE = 5u; const CHROMA_KEY = 6u; const LUT = 7u; const FLIP = 8u;

fn sample_at(uv: vec2f) -> vec4f { return textureSampleLevel(first_input, linear_sampler, uv, 0.0); }

// slots[1]: усиление, контраст, насыщенность, температура. slots[2]: света, тени, оттенок.
fn adjust_color(source: vec3f) -> vec3f {
    let first = params.slots[1];
    let second = params.slots[2];
    var color = source * first.x;
    color *= vec3f(1.0 + 0.25 * first.w, 1.0, 1.0 - 0.25 * first.w);
    color *= vec3f(1.0 + 0.1 * second.z, 1.0 - 0.1 * second.z, 1.0 + 0.1 * second.z);
    let luma = clamp(luminance(color), 0.0, 1.0);
    let shadows = (1.0 - smoothstep(0.0, 0.6, luma)) * second.y * 0.35;
    let highlights = smoothstep(0.4, 1.0, luma) * second.x * 0.35;
    color = color + color * (highlights + shadows) + vec3f(shadows * 0.1);
    color = (color - 0.5) * first.y + 0.5;
    return mix(vec3f(luminance(color)), color, first.z);
}

// slots[1]: направление шага (xy), sigma в пикселях, радиус в шагах.
fn blur(uv: vec2f) -> vec4f {
    let sigma = max(params.slots[1].z, 0.01);
    let radius = i32(params.slots[1].w);
    var total = vec4f(0.0);
    var weight_sum = 0.0;
    for (var step = -radius; step <= radius; step++) {
        let weight = exp(-0.5 * f32(step * step) / (sigma * sigma));
        total += sample_at(uv + params.slots[1].xy * f32(step)) * weight;
        weight_sum += weight;
    }
    return total / weight_sum;
}

fn sharpen(uv: vec2f, center: vec4f) -> vec4f {
    let pixel = params.slots[0].zw;
    let around = (sample_at(uv + vec2f(pixel.x, 0.0)) + sample_at(uv - vec2f(pixel.x, 0.0))
        + sample_at(uv + vec2f(0.0, pixel.y)) + sample_at(uv - vec2f(0.0, pixel.y))) * 0.25;
    let color = center.rgb + (center.rgb - around.rgb) * params.slots[1].x;
    return vec4f(clamp(color, vec3f(0.0), vec3f(center.a)), center.a);
}

// Сглаживает шум, но не смешивает заметно разные цвета: контуры остаются резкими.
fn denoise(uv: vec2f, center: vec4f) -> vec4f {
    let tolerance = max(params.slots[1].x * 0.12, 1e-4);
    var total = vec4f(0.0);
    var weight_sum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let neighbour = sample_at(uv + vec2f(f32(x), f32(y)) * params.slots[0].zw);
            let difference = distance(neighbour.rgb, center.rgb) / tolerance;
            let weight = exp(-0.5 * difference * difference - 0.125 * f32(x * x + y * y));
            total += neighbour * weight;
            weight_sum += weight;
        }
    }
    return total / weight_sum;
}

// slots[1]: цвет фона и похожесть. slots[2].x — мягкость края.
fn chroma_key(center: vec4f) -> vec4f {
    let color = straight(center);
    let key = params.slots[1].rgb;
    let to_chroma = mat2x3f(vec3f(-0.1146, -0.3854, 0.5), vec3f(0.5, -0.4542, -0.0458));
    let gap = distance(color * to_chroma, key * to_chroma);
    let coverage = smoothstep(params.slots[1].w, params.slots[1].w + max(params.slots[2].x, 1e-3), gap);
    // Убираем отсвет фона: ключевой канал не ярче среднего двух других.
    var clean = color;
    if key.g >= key.b { clean.g = min(color.g, max((color.r + color.b) * 0.5, color.r)); }
    else { clean.b = min(color.b, max((color.r + color.g) * 0.5, color.g)); }
    return premultiplied(clean, center.a * coverage);
}

// Таблица цвета лежит лентой: срезы по синему друг за другом. slots[1].x — её сторона.
fn read_lut(cell: vec3f, side: f32) -> vec3f {
    let position = vec2f((cell.b * side + cell.r + 0.5) / (side * side), (cell.g + 0.5) / side);
    return textureSampleLevel(second_input, linear_sampler, position, 0.0).rgb;
}

fn apply_lut(color: vec3f) -> vec3f {
    let side = params.slots[1].x;
    let cell = clamp(color, vec3f(0.0), vec3f(1.0)) * (side - 1.0);
    let slice = floor(cell.b);
    return mix(read_lut(vec3f(cell.rg, slice), side), read_lut(vec3f(cell.rg, min(slice + 1.0, side - 1.0)), side), cell.b - slice);
}

@fragment
fn effect(input: Fragment) -> @location(0) vec4f {
    let center = sample_at(input.uv);
    switch u32(params.slots[0].x) {
        case COLOR: { return premultiplied(clamp(adjust_color(straight(center)), vec3f(0.0), vec3f(1.0)), center.a); }
        case TINT: { return premultiplied(mix(straight(center), luminance(straight(center)) * params.slots[1].rgb, params.slots[1].w), center.a); }
        case VIGNETTE: {
            let distance_to_center = length((input.uv - 0.5) * vec2f(1.0, 0.85)) * 1.45;
            let shade = 1.0 - params.slots[1].x * smoothstep(0.35, 1.0, distance_to_center);
            return vec4f(center.rgb * shade, center.a);
        }
        case BLUR: { return blur(input.uv); }
        case SHARPEN: { return sharpen(input.uv, center); }
        case DENOISE: { return denoise(input.uv, center); }
        case CHROMA_KEY: { return chroma_key(center); }
        case LUT: { return premultiplied(apply_lut(straight(center)), center.a); }
        case FLIP: { return sample_at(mix(input.uv, 1.0 - input.uv, params.slots[1].xy)); }
        default: { return center; }
    }
}
