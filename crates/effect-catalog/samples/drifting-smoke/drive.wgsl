struct Params { from_x: f32, from_y: f32, width: f32, rise: f32, curls: f32 }

// Течение: переносит само себя, горячее тянется вверх, ветер сносит то, где есть дым.
fn advance(cell: vec2u, now: Now, p: Params) {
    let size = vec2f(flow_size);
    let uv = (vec2f(cell) + 0.5) / size;
    let stretch = vec2f(1.0 / now.aspect, 1.0);
    let back = uv - flow_before_look(uv) * now.dt * stretch;
    var way = flow_before_look(back);
    let thick = smoke[flow_place(cell)];
    let some = 1.0 - exp(-thick * 2.0);
    way.y -= some * 1.8 * p.rise * now.dt;
    way += swirl(uv * vec2f(now.aspect, 1.0) * 4.0, now.seconds * 0.6) * some * 1.1 * p.curls * now.dt;
    way += (now.wind - way) * min(some * 1.5 * now.dt, 1.0);
    let near = source_at(uv, vec2f(p.from_x, p.from_y), p.width, now.aspect);
    // Источник дышит, иначе столб рос бы ровным, как по линейке.
    let breath = noise(vec3f(uv * 6.0, now.seconds * 1.7));
    way += (vec2f(breath * 0.35 * p.curls, -0.3 * p.rise * (1.0 + 0.5 * breath)) - way) * near * min(8.0 * now.dt, 1.0);
    flow[flow_place(cell)] = clamp(way * (1.0 - 0.15 * now.dt), vec2f(-4.0), vec2f(4.0));
}
