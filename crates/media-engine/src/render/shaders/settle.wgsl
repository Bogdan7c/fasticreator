// Клип, который лежит на снятой поверхности, выглядит снятым вместе с ней: смазан тем же движением,
// настолько же мягкий и под тем же светом. На входе — холст с одним этим клипом.

// Сложение света: в сигнале экрана светлые буквы на тёмном размылись бы слишком тонко.
fn as_light(color: vec4f) -> vec4f { return premultiplied(decode(straight(color)), color.a); }
fn as_signal(light: vec4f) -> vec4f { return premultiplied(encode(straight(light)), light.a); }

// Смаз. slots[0..2] — точка холста (uv) → где она окажется через половину выдержки, slots[3].x —
// сколько мест сложить.
@fragment
fn smear(input: Fragment) -> @location(0) vec4f {
    let point = vec3f(input.uv, 1.0);
    let depth = dot(params.slots[2].xyz, point);
    let ahead = vec2f(dot(params.slots[0].xyz, point), dot(params.slots[1].xyz, point)) / depth;
    let half_way = select(vec2f(0.0), ahead - input.uv, depth > 0.0);
    let count = max(params.slots[3].x, 1.0);
    var sum = vec4f();
    for (var place = 0.0; place < count; place += 1.0) {
        let share = (place + 0.5) / count * 2.0 - 1.0;
        sum += as_light(look(first_input, input.uv - half_way * share));
    }
    return as_signal(sum / count);
}

// Мягкость вдоль одной оси. slots[0].xy — один пиксель вдоль неё, slots[0].z — размытие в пикселях.
@fragment
fn soften_layer(input: Fragment) -> @location(0) vec4f {
    let blur = params.slots[0].z;
    let reach = i32(ceil(blur * 3.0));
    var sum = vec4f();
    var whole = 0.0;
    for (var place = -reach; place <= reach; place++) {
        let away = f32(place);
        let weight = exp(-0.5 * away * away / (blur * blur));
        sum += as_light(look(first_input, input.uv + params.slots[0].xy * away)) * weight;
        whole += weight;
    }
    return as_signal(sum / whole);
}

// Свет. slots[0..2] — точка холста → точка распрямлённой поверхности; second_input — во сколько раз
// там светлее обычного.
@fragment
fn relight(input: Fragment) -> @location(0) vec4f {
    let color = look(first_input, input.uv);
    let point = vec3f(input.uv, 1.0);
    let depth = dot(params.slots[2].xyz, point);
    if depth <= 0.0 { return color; }
    let at = vec2f(dot(params.slots[0].xyz, point), dot(params.slots[1].xyz, point)) / depth;
    // slots[3].x — чему равна единица на карте света.
    let gain = look(second_input, clamp(at, vec2f(0.0), vec2f(1.0))).rgb * params.slots[3].x;
    return vec4f(min(color.rgb * gain, vec3f(color.a)), color.a);
}
