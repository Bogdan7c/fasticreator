struct Params { from_x: f32, from_y: f32, width: f32, density: f32, fades: f32 }

fn advance(cell: vec2u, now: Now, p: Params) {
    let uv = (vec2f(cell) + 0.5) / vec2f(smoke_size);
    let back = uv - flow_look(uv) * now.dt * vec2f(1.0 / now.aspect, 1.0);
    var thick = smoke_before_look(back);
    // За краем дыма нет.
    if any(back < vec2f(0.0)) || any(back > vec2f(1.0)) { thick = 0.0; }
    thick *= exp(-now.dt / max(p.fades, 0.05));
    let near = source_at(uv, vec2f(p.from_x, p.from_y), p.width, now.aspect);
    let puff = 0.75 + 0.5 * noise(vec3f(uv * 14.0, now.seconds * 2.0));
    thick += near * p.density * 5.0 * puff * now.dt;
    smoke[smoke_place(cell)] = min(thick, 8.0);
}
