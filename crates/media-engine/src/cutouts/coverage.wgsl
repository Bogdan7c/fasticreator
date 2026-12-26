// Сводит белый силуэт к одному байту на точку: какая её доля занята.
@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> told: array<u32>;
// Слов в строке: в каждом четыре точки.
var<immediate> words: u32;

// Движок смешивает свет, а в кадре лежит его запись для экрана.
fn light(signal: f32) -> f32 {
    if signal <= 0.04045 { return signal / 12.92; }
    return pow((signal + 0.055) / 1.055, 2.4);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture);
    if id.x >= words || id.y >= size.y { return; }
    var word = 0u;
    for (var place = 0u; place < 4u; place++) {
        let x = id.x * 4u + place;
        if x >= size.x { break; }
        let share = light(textureLoad(picture, vec2u(x, id.y), 0).g);
        word |= u32(round(clamp(share, 0.0, 1.0) * 255.0)) << (place * 8u);
    }
    told[id.y * words + id.x] = word;
}
