// Готовый кадр подряд лежащими точками, по четыре байта: красный, зелёный, синий, непрозрачность.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> points: array<u32>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) at: vec3u) {
    let size = textureDimensions(picture);
    if any(at.xy >= size) { return; }
    points[at.y * size.x + at.x] = pack4x8unorm(textureLoad(picture, at.xy, 0));
}
