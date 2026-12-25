// Картинка другого клипа как маска слоя. slots[0]: есть ли у слоя своя маска, читать ли яркость вместо
// непрозрачности, показывать ли, наоборот, всё, кроме картинки.
@fragment
fn matte(input: Fragment) -> @location(0) vec4f {
    let picture = look(first_input, input.uv);
    var visible = picture.a;
    if params.slots[0].y > 0.5 {
        // Серое на экране — это половина, поэтому яркость берётся такой, какой её видно.
        visible = encode(vec3f(luminance(straight(picture)))).r * picture.a;
    }
    visible = clamp(visible, 0.0, 1.0);
    if params.slots[0].z > 0.5 { visible = 1.0 - visible; }
    if params.slots[0].x > 0.5 { visible *= look(second_input, input.uv).r; }
    return vec4f(visible, 0.0, 0.0, 1.0);
}
