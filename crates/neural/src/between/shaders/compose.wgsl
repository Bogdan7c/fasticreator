// Готовый кадр в полном размере. Сеть сказала, откуда приехала каждая точка, а сами точки берутся с настоящих
// кадров, поэтому чёткость не зависит от того, в каком размере смотрела сеть.
@group(0) @binding(0) var first: texture_2d<f32>;
@group(0) @binding(1) var second: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> flow: array<vec4f>;
@group(0) @binding(3) var<storage, read> trust: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> points: array<vec2u>;

// Четвёрка чисел сети и доля первого кадра между точками её картинки.
struct Origin { flow: vec4f, share: f32 }

fn origin(place: vec2f) -> Origin {
    let near = clamp(place, vec2f(0.0), vec2f(FRAME - 1u));
    let low = vec2u(near);
    let high = min(low + 1u, FRAME - 1u);
    let past = near - vec2f(low);
    let corners = array<vec2u, 4>(low, vec2u(high.x, low.y), vec2u(low.x, high.y), high);
    let shares = array<f32, 4>((1.0 - past.x) * (1.0 - past.y), past.x * (1.0 - past.y),
        (1.0 - past.x) * past.y, past.x * past.y);
    var sum = Origin(vec4f(0.0), 0.0);
    for (var i = 0u; i < 4u; i++) {
        let at = corners[i].y * WHOLE.x + corners[i].x;
        sum.flow += flow[at] * shares[i];
        // Второе число четвёрки — доверие до сигмоиды.
        sum.share += shares[i] / (1.0 + exp(-trust[at * 2u + 1u].x));
    }
    return sum;
}

fn point_at(picture: texture_2d<f32>, place: vec2f) -> vec4f {
    let last = vec2f(textureDimensions(picture)) - 1.0;
    let near = clamp(place, vec2f(0.0), last);
    let low = vec2i(near);
    let high = min(low + 1, vec2i(last));
    let past = near - vec2f(low);
    return mix(
        mix(textureLoad(picture, low, 0), textureLoad(picture, vec2i(high.x, low.y), 0), past.x),
        mix(textureLoad(picture, vec2i(low.x, high.y), 0), textureLoad(picture, high, 0), past.x),
        past.y);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(first);
    if any(id.xy >= size) { return; }
    let scale = vec2f(size) / vec2f(FRAME);
    let source = origin((vec2f(id.xy) + 0.5) / scale - 0.5);
    let at = vec2f(id.xy);
    let color = mix(point_at(second, at + source.flow.zw * scale), point_at(first, at + source.flow.xy * scale), source.share);
    points[id.y * size.x + id.x] = vec2u(pack2x16float(color.xy), pack2x16float(color.zw));
}
