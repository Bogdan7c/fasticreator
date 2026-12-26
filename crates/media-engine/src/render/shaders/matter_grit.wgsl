// Зёрна песка и снега поверх сплошной поверхности: у каждого свой оттенок.
@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> kind: Look;
@group(0) @binding(2) var<storage, read> grains_before: array<u32>;
@group(0) @binding(3) var<storage, read> grains_after: array<u32>;

struct Grit {
    @builtin(position) position: vec4f,
    // Место внутри зерна: край на единице.
    @location(0) own: vec2f,
    // Ширина края в долях радиуса.
    @location(1) @interpolate(flat) soft: f32,
    @location(2) @interpolate(flat) color: vec4f,
}

@vertex
fn place_grit(@builtin(vertex_index) vertex: u32) -> Grit {
    let number = vertex / 6u;
    let nothing = Grit(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), 0.0, vec4f(0.0));
    if number >= kind.grains.z { return nothing; }
    let shown = shown_between(grains_before[kind.grains.x + number], grains_after[kind.grains.y + number], kind);
    if !shown.is_there { return nothing; }
    let luck = luck_of(number);
    let radius = kind.sizes.z * (0.8 + 0.4 * luck_of(number + 0x51ed270bu));
    // Край шириной не меньше точки холста.
    let soft = 1.0 / max(kind.canvas.z * radius, 1e-3);
    let corner = (quad_corner(vertex % 6u) * 2.0 - 1.0) * (1.0 + soft);
    let at = (shown.place + corner * radius) / kind.canvas.xy;
    let shade = 1.0 + (luck * 2.0 - 1.0) * kind.light.z;
    let color = clamp(kind.color.rgb * shade, vec3f(0.0), vec3f(1.0));
    // Зерно мельче точки холста закрывает её не всю.
    let share = min(kind.canvas.z * radius * 1.8, 1.0);
    return Grit(vec4f(at.x, -at.y, 0.0, 1.0), corner, soft, vec4f(color, kind.color.a * share));
}

@fragment
fn paint_grit(input: Grit) -> @location(0) vec4f {
    let far = length(input.own);
    let alpha = clamp((1.0 - far) / input.soft + 0.5, 0.0, 1.0) * input.color.a;
    return vec4f(input.color.rgb * alpha, alpha);
}
