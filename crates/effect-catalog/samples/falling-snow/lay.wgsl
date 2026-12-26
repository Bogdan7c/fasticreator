struct Params { color: vec3f }

fn pixel(color: Grade, snow: Grade, at: Place, now: Now, p: Params) -> Grade {
    let over = color * (1.0 - snow.a) + snow;
    let along = at.uv.x * COLUMNS - 0.5;
    let left = u32(clamp(along, 0.0, COLUMNS - 2.0));
    let high = mix(drift[left], drift[left + 1u], clamp(along - f32(left), 0.0, 1.0));
    let grain = noise(vec3f(at.uv * vec2f(now.aspect, 1.0) * 60.0, 0.0)) * 0.004;
    let depth = at.uv.y - (1.0 - high - grain * step(0.002, high));
    let cover = smoothstep(0.0, at.texel.y * 2.0, depth) * step(0.0005, high);
    // Чем глубже в сугроб, тем гуще тень.
    let shade = p.color * mix(1.0, 0.72, clamp(depth * 6.0, 0.0, 1.0));
    return mix(over, vec4f(shade, 1.0), cover);
}
