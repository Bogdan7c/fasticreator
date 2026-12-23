// Каждый канал умножается на свою долю.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let answer = source[source_start + id.x] * shares[shares_start + id.x % CHANNELS];
    for (var i = 0u; i < 4u; i++) { result[result_start + id.x * 4u + i] = answer[i]; }
}
