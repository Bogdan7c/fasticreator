// Готовый кадр в полном размере. Сеть сказала, откуда приехала каждая точка, а сами точки берутся с настоящих
// кадров, поэтому чёткость не зависит от того, в каком размере смотрела сеть.
@group(0) @binding(0) var first: texture_2d<f32>;
@group(0) @binding(1) var second: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> flow: array<vec4f>;
@group(0) @binding(3) var<storage, read> trust: array<vec4f>;
@group(0) @binding(4) var<storage, read_write> points: array<vec2u>;

// Какая доля пути между кадрами пройдена: у готового кадра и у того, о котором спросили сеть.
struct Moment { drawn: f32, asked: f32 }
var<immediate> moment: Moment;

// Какую долю пути ответы сети могут не сходиться, пока это ещё неточность, а не загороженное место.
const SLACK = 0.10;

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

// Сеть говорит порознь, откуда точка приехала с первого кадра и со второго. Предмет, который едет ровно, проходит до
// обоих кадров пути в отношении прошедшего времени. Недостача двигает обе точки разом: картинка остаётся той же, но
// встаёт куда надо. Где ответы расходятся сильно, там не движение, а загороженное место: предмет виден только на
// одном кадре, второй ответ случаен, и поправлять по нему нечего.
fn evened(flow: vec4f) -> vec4f {
    let short = flow.xy * (1.0 - moment.asked) + flow.zw * moment.asked;
    let allowed = SLACK * length(flow.zw - flow.xy) + 0.5;
    let kept = 1.0 - smoothstep(allowed, 2.0 * allowed, length(short));
    return flow - vec4f(short, short) * kept;
}

// Где стоит в кадре, о котором спросили сеть, точка, которая в готовом кадре стоит в `place`. Путь известен только
// в том кадре, поэтому место уточняется в несколько приёмов.
fn asked_place(place: vec2f) -> vec2f {
    let wait = moment.asked - moment.drawn;
    if wait == 0.0 { return place; }
    var found = place;
    for (var i = 0u; i < 4u; i++) {
        let flow = evened(origin(found).flow);
        found = place + (flow.zw - flow.xy) * wait;
    }
    return found;
}

// Доля первого кадра. К нему ближе — ему и вера, но загороженное место так и берётся с того кадра, где его видно.
fn share_now(share: f32) -> f32 {
    let first = share * (1.0 - moment.drawn) / (1.0 - moment.asked);
    let second = (1.0 - share) * moment.drawn / moment.asked;
    return first / max(first + second, 1e-6);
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
    // Сдвиги сеть считает в своих точках, а кадр бывает крупнее.
    let place = asked_place((vec2f(id.xy) + 0.5) / scale - 0.5);
    let source = origin(place);
    let even = evened(source.flow);
    let at = (place + 0.5) * scale - 0.5;
    let color = mix(point_at(second, at + even.zw * scale), point_at(first, at + even.xy * scale), share_now(source.share));
    points[id.y * size.x + id.x] = vec2u(pack2x16float(color.xy), pack2x16float(color.zw));
}
