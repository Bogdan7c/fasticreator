// Соседние кадры одного файла, сложенные в долях: смаз при ускорении и плавное замедление.
// slots[0].y — доля второго кадра.
@fragment
fn dissolve(input: Fragment) -> @location(0) vec4f {
    let before = textureSampleLevel(first_input, linear_sampler, input.uv, 0.0);
    let next = textureSampleLevel(second_input, linear_sampler, input.uv, 0.0);
    return mix(before, next, params.slots[0].y);
}
