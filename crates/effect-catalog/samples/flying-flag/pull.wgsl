struct Params { gusts: f32 }

// Насколько нить до соседа тянет узел: длиннее положенного не бывает, а сжаться может — так появляются складки.
fn thread(own: vec3f, cell: vec2i, way: vec2i, now: Now) -> vec4f {
    let other = cell + way;
    if any(other < vec2i(0)) || any(other >= vec2i(cloth_size)) { return vec4f(0.0); }
    let apart = cloth_before_at(other).place - own;
    let long = length(apart);
    let rest = length(vec2f(way) / vec2f(cloth_size - 1u) * vec2f(now.aspect, 1.0));
    let extra = long - rest;
    // Дальние нити держат длину, ближние — форму.
    let stiff = select(0.12, 1.0, extra > 0.0);
    return vec4f(apart / max(long, 1e-5) * extra * stiff, 1.0);
}

fn advance(cell: vec2u, now: Now) {
    let place = cloth_place(cell);
    var knot = cloth_before[place];
    if cell.x > 0u {
        let own = vec2i(cell);
        var sum = vec4f(0.0);
        for (var y = -1; y <= 1; y += 1) {
            for (var x = -1; x <= 1; x += 1) {
                if x != 0 || y != 0 { sum += thread(knot.place, own, vec2i(x, y), now); }
            }
        }
        sum += thread(knot.place, own, vec2i(-3, 0), now) + thread(knot.place, own, vec2i(3, 0), now);
        sum += thread(knot.place, own, vec2i(0, -3), now) + thread(knot.place, own, vec2i(0, 3), now);
        // Без перебора: узлы, которые тянут друг друга разом, иначе дрожали бы через одного.
        knot.place += sum.xyz / max(sum.w, 1.0);
        // Ткань не гнётся острее, чем позволяет толщина.
        let along = cloth_before_at(own + vec2i(1, 0)).place + cloth_before_at(own - vec2i(1, 0)).place;
        let down = cloth_before_at(own + vec2i(0, 1)).place + cloth_before_at(own - vec2i(0, 1)).place;
        if all(own + 1 < vec2i(cloth_size)) && cell.y > 0u { knot.place.z = mix(knot.place.z, (along.z + down.z) * 0.25, 0.1); }
        // Дальше своей длины от древка узел не уйдёт, как бы ни дуло.
        let hook = vec3f(0.0, f32(cell.y) / f32(cloth_size.y - 1u), 0.0);
        let most = now.aspect * f32(cell.x) / f32(cloth_size.x - 1u) * 1.02;
        let away = knot.place - hook;
        if length(away) > most { knot.place = hook + away / length(away) * most; }
    }
    cloth[place] = knot;
}
