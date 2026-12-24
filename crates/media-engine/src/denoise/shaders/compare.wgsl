// Насколько соседний кадр не похож на этот, по клеткам в четыре точки. Единица — ровно на столько, на сколько их
// обязан развести шум. Точки группы стоят вплотную: через одну видеокарта читает их в девять раз дольше.
var<workgroup> differ: array<f32, 64u * NEAR>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u, @builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) index: u32) {
    let at = min(id.xy, SIZE - 1u);
    let own = seen(at);
    let noise = 1.0 / (6.0 * noise_at(at));
    // Соседи
    workgroupBarrier();
    // В группе четыре клетки.
    for (var i = index; i < 4u * NEAR; i += 64u) {
        let part = vec2u((i / NEAR) & 1u, i / NEAR / 2u);
        let cell = group.xy * 2u + part;
        if any(cell >= CELLS) { continue; }
        let near = i % NEAR;
        var sum = 0.0;
        for (var j = 0u; j < 16u; j++) {
            let place = part * 4u + vec2u(j % 4u, j / 4u);
            sum += differ[(place.y * 8u + place.x) * NEAR + near];
        }
        apart[(cell.y * CELLS.x + cell.x) * NEAR + near] = sum / 16.0;
    }
}
