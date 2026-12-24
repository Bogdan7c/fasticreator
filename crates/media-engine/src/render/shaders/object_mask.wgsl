// Вырезанный предмет на картинке клипа или на холсте: перевод маски файла на место, сдвиг края и его
// чёткость. Мягкость после этого добавляет общее размытие.
struct Params {
    // Строки перевода uv маски в координаты картинки клипа от её середины. Первые две умножены на глубину.
    to_shape_x: vec4f,
    to_shape_y: vec4f,
    to_depth: vec4f,
    // Половина ширины и высоты картинки клипа, на сколько край отступает наружу, чёткость края.
    shape: vec4f,
}

@group(0) @binding(0) var object: texture_2d<f32>;
// Место второй картинки: у проходов масок их всегда две.
@group(0) @binding(1) var unused: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

const RINGS = 4;
const RAYS = 16;

// За краем картинки предмета нет.
fn share_at(point: vec2f) -> f32 {
    let uv = point / params.shape.xy * 0.5 + 0.5;
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return 0.0; }
    return look(object, uv).r;
}

@fragment
fn object_mask(input: Fragment) -> @location(0) vec4f {
    let place = vec3f(input.uv, 1.0);
    let depth = max(dot(params.to_depth.xyz, place), 1e-6);
    let point = vec2f(dot(params.to_shape_x.xyz, place), dot(params.to_shape_y.xyz, place)) / depth;
    var share = share_at(point);
    let reach = params.shape.z;
    if reach != 0.0 {
        // Край отступает наружу к самому плотному соседу, внутрь — к самому пустому.
        for (var ring = 1; ring <= RINGS; ring++) {
            let radius = abs(reach) * f32(ring) / f32(RINGS);
            for (var ray = 0; ray < RAYS; ray++) {
                let angle = 6.283185307 * f32(ray) / f32(RAYS);
                let near = share_at(point + radius * vec2f(cos(angle), sin(angle)));
                share = select(min(share, near), max(share, near), reach > 0.0);
            }
        }
    }
    // Чёткий край — та же маска с более крутым переходом вокруг середины.
    let steepness = 1.0 / (1.0 - params.shape.w);
    return vec4f(clamp((share - 0.5) * steepness + 0.5, 0.0, 1.0), 0.0, 0.0, 1.0);
}
