struct Params { wind: f32, gusts: f32, weight: f32 }

// Куда смотрит ткань у этого узла.
fn faces(cell: vec2i) -> vec3f {
    let across = cloth_before_at(cell + vec2i(1, 0)).place - cloth_before_at(cell - vec2i(1, 0)).place;
    let down = cloth_before_at(cell + vec2i(0, 1)).place - cloth_before_at(cell - vec2i(0, 1)).place;
    let whole = cross(across, down);
    return whole / max(length(whole), 1e-9);
}

fn advance(cell: vec2u, now: Now, p: Params) {
    let place = cloth_place(cell);
    var knot = cloth_before[place];
    if knot.is_ready == 0.0 {
        knot.place = flat_place(cell, cloth_size, now.aspect);
        // Едва заметная неровность: идеально плоской ткани ветру зацепить нечего.
        knot.place.z = noise(vec3f(knot.place.xy * 3.0, 0.5)) * 0.02 * knot.place.x;
        knot.is_ready = 1.0;
    }
    knot.from_ = knot.place;
    // Порывы бегут по ветру, поэтому и складки бегут от древка к краю.
    let strength = p.wind * 2.2;
    let along = knot.place.x - now.seconds * strength * 0.75;
    let gust = noise(vec3f(along * 0.9, knot.place.y * 0.8, now.seconds * 0.5));
    let side = noise(vec3f(along * 2.6, knot.place.y * 1.3 + 9.0, now.seconds * 0.7));
    let lift = noise(vec3f(along * 1.7, knot.place.y * 1.1 - 5.0, now.seconds * 0.6));
    let swing = strength * p.gusts;
    let air = vec3f(strength + swing * 0.4 * gust, swing * 0.35 * lift, swing * 1.7 * side) + vec3f(now.wind * 2.0, 0.0);
    // Ветер упирается в ткань там, где она стоит к нему поперёк, а вдоль неё почти скользит.
    let against = air - knot.way;
    let way = faces(vec2i(cell));
    knot.way += (way * dot(against, way) * 7.0 + against * 0.5) * now.dt;
    knot.way += vec3f(now.gravity * p.weight * 1.6, 0.0) * now.dt;
    if cell.x > 0u { knot.place += knot.way * now.dt; }
    cloth[place] = knot;
}
