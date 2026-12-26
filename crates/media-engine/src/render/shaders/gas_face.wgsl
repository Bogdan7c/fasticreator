// Дым и огонь на холсте: дым заслоняет, а пламя светит.
@group(0) @binding(0) var lighted: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> kind: GasLook;

// Цвет пламени от едва тёплого до самого жаркого: тёмный, свой, почти белый.
fn flame_of(heat: f32) -> vec3f {
    let base = kind.flame.rgb;
    // Остывающее уходит в тёмно-оранжевый, а не в красный: на сером фоне красный читался бы розовым.
    let deep = base * mix(vec3f(1.0), base, 0.5) * vec3f(0.8, 0.62, 0.3);
    let pale = mix(base, vec3f(1.0, 0.95, 0.8), 0.75);
    var color = mix(deep * 0.0, deep, smoothstep(0.06, 0.22, heat));
    color = mix(color, base, smoothstep(0.2, 0.5, heat));
    return mix(color, pale, smoothstep(0.5, 0.95, heat));
}

@fragment
fn gas_face(input: Fragment) -> @location(0) vec4f {
    let place = (input.uv * 2.0 - 1.0) * kind.canvas.xy;
    let uv = (place - kind.air.xy) / kind.air.zw;
    if any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return vec4f(0.0); }
    let own = curved(lighted, uv);
    if own.x + own.y < 1e-4 { return vec4f(0.0); }
    // Клуб круглый: с освещённой стороны он светлее, с другой — темнее.
    let cell = 1.5 / vec2f(textureDimensions(lighted));
    let across = curved(lighted, uv + vec2f(cell.x, 0.0)).x - curved(lighted, uv - vec2f(cell.x, 0.0)).x;
    let down = curved(lighted, uv + vec2f(0.0, cell.y)).x - curved(lighted, uv - vec2f(0.0, cell.y)).x;
    let tilt = -dot(vec2f(across, down), TO_LIGHT) * kind.sizes.z;
    let shade = kind.sizes.w;
    let bright = 1.0 + shade * (0.55 * own.z - 0.5 + clamp(tilt * 0.5, -0.3, 0.3));
    let veil = (1.0 - exp(-own.x * kind.sizes.z)) * kind.smoke.a;
    var color = kind.smoke.rgb * bright + kind.flame.rgb * kind.flame.a * own.w * 0.9;
    color = clamp(color, vec3f(0.0), vec3f(1.0)) * veil;
    // Пламя складывается с тем, что за ним, но не выцветает на светлом.
    let light = flame_of(own.y) * kind.flame.a * select(0.0, 1.0, kind.sizes.y > 0.5);
    let peak = clamp(max(light.r, max(light.g, light.b)), 0.0, 1.0);
    return vec4f(color * (1.0 - peak * 0.7) + light, 1.0 - (1.0 - veil) * (1.0 - peak));
}
