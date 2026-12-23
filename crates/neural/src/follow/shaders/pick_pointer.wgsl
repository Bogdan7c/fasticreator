// Числа, которые выбрало решение.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x < WIDTH { result[result_start + id.x] = picked(id.x); }
}
