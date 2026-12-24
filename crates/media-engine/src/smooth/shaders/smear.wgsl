// Среднее нескольких кадров. Числа файла уложены с запасом по краям: сначала запас снимают, потом складывают свет.
// Знак сохраняется: у съёмки с запасом бывают числа ниже чёрного.
fn light(packed: vec3f) -> vec3f {
    let own = (packed - SHIFT) / GAIN;
    return sign(own) * pow(abs(own), vec3f(GAMMA));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let size = textureDimensions(picture0);
    if any(id.xy >= size) { return; }
    var sum = vec3f();
    // Кадры
    let mean = sum * SHARE;
    let own = sign(mean) * pow(abs(mean), vec3f(1.0 / GAMMA));
    let color = own * GAIN + SHIFT;
    points[id.y * size.x + id.x] = vec2u(pack2x16float(color.rg), pack2x16float(vec2f(color.b, 1.0)));
}
