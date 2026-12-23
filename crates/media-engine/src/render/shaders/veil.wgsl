// То, что закрывает поверхность, вычитается из маски слоя. slots[0..2] — точка холста (uv) → точка
// накидки; slots[3].x — есть ли у слоя своя маска.
@fragment
fn veil(input: Fragment) -> @location(0) vec4f {
    var visible = 1.0;
    if params.slots[3].x > 0.5 { visible = look(second_input, input.uv).r; }
    let point = vec3f(input.uv, 1.0);
    let depth = dot(params.slots[2].xyz, point);
    let at = vec2f(dot(params.slots[0].xyz, point), dot(params.slots[1].xyz, point)) / depth;
    // За горизонтом плоскости и за краем накидки закрывать нечему.
    let is_inside = depth > 0.0 && all(at >= vec2f(0.0)) && all(at <= vec2f(1.0));
    if is_inside { visible *= 1.0 - look(first_input, at).r; }
    return vec4f(visible, 0.0, 0.0, 1.0);
}
