// Общая часть всех шейдеров: полноэкранный треугольник и помощники для работы с цветом.
struct Fragment {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn fullscreen(@builtin(vertex_index) index: u32) -> Fragment {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return Fragment(vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

// Углы четырёхугольника из двух треугольников, от 0 до 1.
fn quad_corner(vertex: u32) -> vec2f {
    return vec2f(f32(vertex == 1u || vertex == 3u || vertex == 4u), f32(vertex == 2u || vertex >= 4u));
}

const LUMA_709 = vec3f(0.2126, 0.7152, 0.0722);
fn luminance(color: vec3f) -> f32 { return dot(color, LUMA_709); }

// Цвет хранится умноженным на альфу; поканальные эффекты работают с чистым цветом.
fn straight(color: vec4f) -> vec3f { return color.rgb / max(color.a, 1e-5); }
fn premultiplied(color: vec3f, alpha: f32) -> vec4f { return vec4f(color * alpha, alpha); }

// Читает картинку с плавным переходом между пикселями; за краем повторяется крайний.
fn look(picture: texture_2d<f32>, uv: vec2f) -> vec4f { return textureSampleLevel(picture, linear_sampler, uv, 0.0); }

// Место пикселя, который сейчас рисуется.
struct Place {
    // Положение на картинке: от 0 у левого верхнего угла до 1 у правого нижнего.
    uv: vec2f,
    // Расстояние до соседнего пикселя в тех же единицах.
    texel: vec2f,
}

// Режимы наложения; номера те же, что в `render/layers.rs`.
fn blend_colors(below: vec3f, above: vec3f, mode: f32) -> vec3f {
    if mode == 0.0 { return above; }
    // Пересвет за пределами 0..1 ломает формулы режимов.
    let b = clamp(below, vec3f(0.0), vec3f(1.0));
    let a = clamp(above, vec3f(0.0), vec3f(1.0));
    switch u32(mode) {
        case 1u: { return min(b, a); }
        case 2u: { return b * a; }
        case 3u: { return color_burn(b, a); }
        case 4u: { return max(b, a); }
        case 5u: { return screen_colors(b, a); }
        case 6u: { return b + a; }
        case 7u: { return color_dodge(b, a); }
        case 8u: { return hard_light(a, b); }
        case 9u: { return soft_light(b, a); }
        case 10u: { return hard_light(b, a); }
        default: { return abs(b - a); }
    }
}

fn screen_colors(b: vec3f, a: vec3f) -> vec3f { return b + a - b * a; }

fn color_burn(b: vec3f, a: vec3f) -> vec3f {
    let burnt = 1.0 - min(vec3f(1.0), (1.0 - b) / max(a, vec3f(1e-5)));
    return select(burnt, vec3f(1.0), b >= vec3f(1.0));
}

fn color_dodge(b: vec3f, a: vec3f) -> vec3f {
    let dodged = min(vec3f(1.0), b / max(1.0 - a, vec3f(1e-5)));
    return select(dodged, vec3f(0.0), b <= vec3f(0.0));
}

fn hard_light(b: vec3f, a: vec3f) -> vec3f {
    return select(screen_colors(b, 2.0 * a - 1.0), b * 2.0 * a, a <= vec3f(0.5));
}

fn soft_light(b: vec3f, a: vec3f) -> vec3f {
    let curve = select(sqrt(b), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3f(0.25));
    let darker = b - (1.0 - 2.0 * a) * b * (1.0 - b);
    return select(b + (2.0 * a - 1.0) * (curve - b), darker, a <= vec3f(0.5));
}

// Обработанная картинка поверх нетронутой: `amount` 0 — обработки не видно.
fn strengthen(untouched: vec4f, processed: vec4f, mode: f32, amount: f32) -> vec4f {
    if mode == 0.0 { return mix(untouched, processed, amount); }
    let color = blend_colors(straight(untouched), straight(processed), mode);
    return mix(untouched, premultiplied(color, processed.a), amount);
}
