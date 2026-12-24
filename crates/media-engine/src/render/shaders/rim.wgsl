// Края кадра, достроенные из соседних. Их ролик хранит свет в шкале глаза, уложенный кривой: белый
// лист и блики над ним помещаются в числа от нуля до единицы.

// slots[0]: самый яркий свет и показатель кривой.
@fragment
fn rim_code(input: Fragment) -> @location(0) vec4f {
    let color = textureSampleLevel(first_input, linear_sampler, input.uv, 0.0);
    let share = clamp(color.rgb / params.slots[0].x, vec3f(0.0), vec3f(1.0));
    return vec4f(pow(share, vec3f(params.slots[0].y)), 1.0);
}

// Кадр посреди достроенных краёв. first_input — сам кадр, second_input — ролик краёв.
// slots[0]: те же числа кривой, затем ширина перехода от кадра к краям в ширинах картинки и высота
// картинки в тех же ширинах. slots[1]: размер холста и размер кадра в точках.
// slots[2].x: во сколько раз ролик шире кадра.
@fragment
fn rim_around(input: Fragment) -> @location(0) vec4f {
    let canvas = params.slots[1].xy;
    let frame = params.slots[1].zw;
    // Точки кадра попадают на точки холста ровно, поэтому резкость не теряется.
    let uv = (input.uv - 0.5) * canvas / frame + 0.5;
    let aspect = params.slots[0].w;
    let depth = min(uv, 1.0 - uv) * vec2f(1.0, aspect);
    let own = clamp(min(depth.x, depth.y) / params.slots[0].z, 0.0, 1.0);
    let picture = textureSampleLevel(first_input, linear_sampler, uv, 0.0);
    if own >= 1.0 { return picture; }
    let around = (uv - 0.5) / params.slots[2].x + 0.5;
    let code = max(textureSampleLevel(second_input, linear_sampler, around, 0.0).rgb, vec3f(0.0));
    let rim = pow(code, vec3f(1.0 / params.slots[0].y)) * params.slots[0].x;
    return mix(vec4f(rim, 1.0), picture, own);
}
