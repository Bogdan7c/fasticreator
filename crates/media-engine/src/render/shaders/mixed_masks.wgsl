// Смесь масок двух кадров файла: на замедлении картинка бывает смешана из них же.
struct Params {
    share: f32,
}

@group(0) @binding(0) var first: texture_2d<f32>;
@group(0) @binding(1) var second: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

@fragment
fn mixed_masks(input: Fragment) -> @location(0) vec4f {
    let shares = vec2f(look(first, input.uv).r, look(second, input.uv).r);
    return vec4f(mix(shares.x, shares.y, params.share), 0.0, 0.0, 1.0);
}
