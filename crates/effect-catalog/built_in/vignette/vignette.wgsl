// Затемнение к краям. В шкале глаза умножение — точное ослабление света, как в объективе.
struct Params { strength: f32 }

fn pixel(color: Grade, at: Place, p: Params) -> Grade {
    let from_center = length((at.uv - 0.5) * vec2f(1.0, 0.85)) * 1.45;
    return vec4f(color.rgb * (1.0 - p.strength * smoothstep(0.35, 1.0, from_center)), color.a);
}
