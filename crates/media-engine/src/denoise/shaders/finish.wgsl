// Чистая яркость и чистый цвет снова становятся картинкой, числа которой уложены, как в лёгкой копии.
@group(0) @binding(0) var<storage, read> light: array<u32>;
@group(0) @binding(1) var<storage, read> tint: array<u32>;
@group(0) @binding(2) var<storage, read_write> points: array<vec2u>;

fn tint_at(at: vec2u) -> vec2f { return unpack2x16float(tint[at.y * HALF.x + at.x]); }

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= SIZE) { return; }
    let place = clamp((vec2f(id.xy) + 0.5) / 2.0 - 0.5, vec2f(0.0), vec2f(HALF - 1u));
    let low = vec2u(place);
    let high = min(low + 1u, HALF - 1u);
    let past = place - vec2f(low);
    let color = mix(mix(tint_at(low), tint_at(vec2u(high.x, low.y)), past.x),
        mix(tint_at(vec2u(low.x, high.y)), tint_at(high), past.x), past.y);
    let number = id.y * SIZE.x + id.x;
    let rgb = to_rgb(vec3f(unpack2x16float(light[number]).x, color)) * GAIN + SHIFT;
    points[number] = vec2u(pack2x16float(rgb.rg), pack2x16float(vec2f(rgb.b, 1.0)));
}
