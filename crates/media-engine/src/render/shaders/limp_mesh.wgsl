// Картинка на гибкой сетке. Клетки приходят списком от дальних к ближним, и складка закрывает то, что под ней.
struct Limp {
    // Стороны картинки и кадра, в пикселях проекта.
    sides: vec4f,
    // Видимая часть картинки в её uv.
    visible: vec4f,
    // Есть ли своя маска; сила света в складках.
    look: vec4f,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var own_mask: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> limp: Limp;
@group(0) @binding(4) var<storage, read> knots: array<vec4f>;
// От дальних к ближним: начало сетки, столбец, ряд; последнее число — клетки больше нет.
@group(0) @binding(5) var<storage, read> cells: array<vec4f>;

// Свет падает сверху слева и немного от зрителя. Ось Y смотрит вниз.
const LIGHT = vec3f(-0.45, -0.55, 0.7);

struct Draped {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) normal: vec3f,
}

@vertex
fn place_drape(@builtin(vertex_index) vertex: u32) -> Draped {
    let quads = FINE * FINE;
    let cell = cells[vertex / (6u * quads)];
    // Порванную клетку видеокарта отбросит до закраски.
    if cell.w > 0.5 { return Draped(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), vec3f(0.0)); }
    let quad = vertex / 6u % quads;
    let part = (vec2f(vec2u(quad % FINE, quad / FINE)) + quad_corner(vertex % 6u)) / f32(FINE);
    let head = u32(cell.x);
    let own = vec2i(cell.yz);
    let surface = surface_in(head, own, part);
    let window = knots[head + 1u];
    let sides = knots[head].xy - 1.0;
    let point = mix(window.xy, window.zw, (cell.yz + part) / sides);
    let at = surface.place.xy / limp.sides.zw * vec2f(2.0, -2.0);
    return Draped(vec4f(at, 0.0, 1.0), point / limp.sides.xy + 0.5, cross(surface.across, surface.down));
}

// Четырёхугольников в стороне клетки: по ним складка гнётся гладко. То же число — в `render/limp.rs`.
const FINE = 4u;

fn lit(normal: vec3f) -> f32 {
    let long = length(normal);
    if long < 1e-9 { return 1.0; }
    var facing = normal / long;
    // Изнанка освещена так же, но сквозь ткань света доходит меньше.
    var share = 1.0;
    if facing.z < 0.0 {
        facing = -facing;
        share = 0.8;
    }
    let light = normalize(LIGHT);
    return share * clamp(dot(facing, light) / light.z, 0.15, 1.6);
}

@fragment
fn paint_drape(input: Draped) -> @location(0) vec4f {
    let texel = max(fwidth(input.uv), vec2f(1e-7));
    let inside = min(input.uv - limp.visible.xy, limp.visible.zw - input.uv) / texel;
    var color = textureSample(picture, linear_sampler, input.uv);
    if limp.look.x > 0.5 { color *= look(own_mask, input.uv).r; }
    let shade = mix(1.0, lit(input.normal), limp.look.y);
    let seen = clamp(min(inside.x, inside.y) + 0.5, 0.0, 1.0);
    return vec4f(color.rgb * max(shade, 0.0), color.a) * seen;
}
