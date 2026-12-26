// Та же фигура титра, но гибкая: четырёхугольник делится на мелкие, и каждый угол встаёт, куда велит сетка. Читается
// вместе с `letters.wgsl`; начало сетки фигуры — последнее число `edge`, ноль — фигура твёрдая.
@group(0) @binding(3) var<storage, read> knots: array<vec4f>;

// Четырёхугольников в стороне фигуры. То же число — в `render/limp.rs`.
const FINE = 16u;

@vertex
fn place_bent_shape(@builtin(vertex_index) vertex: u32) -> ShapeFragment {
    let quads = FINE * FINE;
    let index = vertex / (6u * quads);
    let shape = shapes.list[index];
    let quad = vertex / 6u % quads;
    let part = (vec2f(vec2u(quad % FINE, quad / FINE)) + quad_corner(vertex % 6u)) / f32(FINE);
    let place = mix(shape.area.xy, shape.area.zw, part);
    var stands = place;
    if shape.edge.w > 0.5 { stands = bent_point(u32(shape.edge.w) - 1u, place).xy; }
    let at = vec2f(dot(shape.row_x.xyz, vec3f(stands, 1.0)), dot(shape.row_y.xyz, vec3f(stands, 1.0)));
    let clip = at / shapes.sizes.xy * 2.0 - 1.0;
    return ShapeFragment(vec4f(clip.x, -clip.y, 0.0, 1.0), place, index);
}
