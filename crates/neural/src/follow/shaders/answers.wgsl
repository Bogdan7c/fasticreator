// Ответы сети: признаки точки, сложенные по правилу каждого ответа.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    for (var answer = 0u; answer < ANSWERS; answer++) {
        var sum = 0.0;
        for (var i = 0u; i < LANES; i++) {
            sum += dot(picture[picture_start + id.x * LANES + i],
                rules[rules_start + answer * LANES + i]);
        }
        result[result_start + id.x * ANSWERS + answer] = sum;
    }
}
