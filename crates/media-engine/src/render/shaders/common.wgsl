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
