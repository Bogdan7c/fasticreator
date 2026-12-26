// Та же фигура титра, но её унесла физика: сначала своё движение, потом тело. Читается вместе с `letters.wgsl`; начало
// позы фигуры — последнее число `edge`, ноль — фигура стоит.
@group(0) @binding(3) var<storage, read> places: array<vec4f>;

@vertex
fn place_ridden_shape(@builtin(vertex_index) vertex: u32) -> ShapeFragment {
    let shape = shapes.list[vertex / 6u];
    let place = mix(shape.area.xy, shape.area.zw, quad_corner(vertex % 6u));
    var at = vec2f(dot(shape.row_x.xyz, vec3f(place, 1.0)), dot(shape.row_y.xyz, vec3f(place, 1.0)));
    if shape.edge.w > 0.5 {
        let head = u32(shape.edge.w) - 1u;
        // Тело знает место в отсчёте набора, а фигура уже стоит в пикселях холста.
        let own = at / shapes.ground.x - shapes.ground.yz;
        at = (ridden(own, 1.0, places[head], places[head + 1u]) + shapes.ground.yz) * shapes.ground.x;
    }
    let clip = at / shapes.sizes.xy * 2.0 - 1.0;
    return ShapeFragment(vec4f(clip.x, -clip.y, 0.0, 1.0), place, vertex / 6u);
}
