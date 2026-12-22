// Затемнение к краям.
struct Params { strength: f32 }

fn pixel(color: vec4f, at: Place, p: Params) -> vec4f {
    let from_center = length((at.uv - 0.5) * vec2f(1.0, 0.85)) * 1.45;
    return vec4f(color.rgb * (1.0 - p.strength * smoothstep(0.35, 1.0, from_center)), color.a);
}
