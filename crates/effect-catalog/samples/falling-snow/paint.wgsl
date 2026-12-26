struct Params { size: f32, color: vec3f }

fn corner(i: u32, corner: vec2f, now: Now, p: Params) -> Quad {
    let flake = flakes[i];
    let side = p.size * mix(0.25, 1.0, flake.near * flake.near);
    // На быстром ветру снежинка вытягивается вдоль пути, как на снимке.
    let along = flake.way / max(length(flake.way), 1e-4);
    let long = side + length(flake.way) * 0.012;
    let side_ = corner * 2.0 - 1.0;
    let place = flake.place - vec2f(now.aspect * 0.1, 0.0) + (along * side_.x * long + vec2f(-along.y, along.x) * side_.y * side) * 0.5;
    return Quad(place, corner, vec4f(p.color, mix(0.35, 0.95, flake.near)), vec4f(flake.near, 0.0, 0.0, 0.0));
}

fn paint(quad: Quad) -> Grade {
    let reach = length(quad.uv * 2.0 - 1.0);
    // Дальние снежинки мягче: они не в фокусе.
    let soft = 1.0 - smoothstep(mix(0.0, 0.45, quad.extra.x), 1.0, reach);
    return premultiplied(quad.color.rgb, quad.color.a * soft);
}
