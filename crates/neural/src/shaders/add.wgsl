// Поэлементное сложение.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    result[result_start + id.x] = first[first_start + id.x] + second[second_start + id.x];
}
