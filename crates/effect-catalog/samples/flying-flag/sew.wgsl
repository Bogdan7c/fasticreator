struct Params { size: f32, folds: f32 }

fn knot_at(cell: vec2i) -> vec3f { return cloth_at(cell).place; }

fn corner(cell: vec2u, corner: vec2f, now: Now, p: Params) -> Quad {
    let own = vec2i(cell) + vec2i(corner);
    let place = knot_at(own);
    let across = knot_at(own + vec2i(1, 0)) - knot_at(own - vec2i(1, 0));
    let down = knot_at(own + vec2i(0, 1)) - knot_at(own - vec2i(0, 1));
    let faces = normalize(cross(across, down) + vec3f(0.0, 0.0, 1e-6));
    // Свет сверху слева. Обратная сторона ткани освещена так же.
    let light = dot(faces * sign(faces.z + 1e-6), normalize(vec3f(-0.55, -0.45, 0.75)));
    let shade = 1.0 + (light - 0.75) * 1.1 * p.folds;
    let middle = vec2f(now.aspect, 1.0) * 0.5;
    let near = 1.0 + place.z * 0.25;
    let shown = middle + (place.xy - middle) * p.size * near;
    let size = vec2f(cloth_size - 1u);
    return Quad(shown, vec2f(min(own, vec2i(cloth_size) - 1)) / size, vec4f(shade), vec4f(0.0));
}

fn paint(quad: Quad, clip: GradePicture) -> Grade {
    let color = look(clip, quad.uv);
    return vec4f(color.rgb * max(quad.color.r, 0.0), color.a);
}
