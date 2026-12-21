// Общая часть всех проходов: параметры, входы и полноэкранный треугольник.
struct Params { slots: array<vec4f, 8> }
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var first_input: texture_2d<f32>;
@group(0) @binding(2) var second_input: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;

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
