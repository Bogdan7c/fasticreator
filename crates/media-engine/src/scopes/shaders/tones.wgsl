// Каким цветом окрашена каждая ступень яркости: из этого складывается подгонка под образец.
@group(0) @binding(0) var picture: texture_2d<f32>;
// Для каждой ступени: сколько точек, суммы трёх цветов и сумма квадратов цветности.
@group(0) @binding(1) var<storage, read_write> tones: array<atomic<u32>>;

struct Params {
    stride: u32,
}
var<immediate> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    let at = id.xy * params.stride;
    if at.x >= size.x || at.y >= size.y { return; }
    let color = clamp(textureLoad(picture, at, 0).rgb, vec3f(0.0), vec3f(1.0));
    // Чистая чернота — это поля вокруг картинки, а не съёмка: в подгонке им не место.
    if all(color == vec3f(0.0)) { return; }
    let first = u32(dot(color, LUMA) * f32(LEVELS - 1u) + 0.5) * TONE_NUMBERS;
    let levels = vec3u(color * 255.0 + 0.5);
    let tint = chroma(color);
    atomicAdd(&tones[first], 1u);
    for (var channel = 0u; channel < 3u; channel++) {
        atomicAdd(&tones[first + 1u + channel], levels[channel]);
    }
    atomicAdd(&tones[first + 4u], u32(dot(tint, tint) * TINT_SCALE + 0.5));
}
