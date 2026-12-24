// Готовый холст: цвет делится на вес. Непрозрачность говорит, видел ли это место хоть кто-то.
@group(0) @binding(0) var<storage, read> canvas: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> picture: array<vec2u>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= CANVAS) { return; }
    let index = id.y * CANVAS.x + id.x;
    let sum = canvas[index];
    let seen = select(0.0, 1.0, sum.w > 1e-7);
    let color = sum.rgb / max(sum.w, 1e-7) * seen;
    picture[index] = vec2u(pack2x16float(color.rg), pack2x16float(vec2f(color.b, seen)));
}
