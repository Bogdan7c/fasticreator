// Всё, что тише самого громкого места больше чем на 80 дБ, сеть не различает.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * 2u * BANDS { return; }
    let level = max(levels[levels_start + id.x], peak[peak_start] - 8.0);
    result[result_start + id.x] = (level + 4.0) * 0.25;
}
