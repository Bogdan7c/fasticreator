// Поправка блока, растянутая на полную картинку, прибавляется к сдвигу. Сдвиг блок считал в своих точках.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let place = (vec2f(vec2u(id.x % WIDTH, id.x / WIDTH)) + 0.5) / SCALE - 0.5;
    let sum = before(id.x) + rough_at(place, 0u) * SCALE;
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = sum[i]; }
}
