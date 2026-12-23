// Ответ о точке: куда повёрнута поверхность, видна ли она вообще и где стоит.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let normal = normals[normals_start + id.x].xyz;
    let point = points[points_start + id.x].xyz;
    // Расстояние сеть отдаёт логарифмом, а два других числа — в его долях.
    let far = exp(point.z);
    let place = vec3f(point.xy * far, far);
    let straight = normal / max(length(normal), 1e-6);
    let share = 1.0 / (1.0 + exp(-masks[masks_start + id.x].x));
    let numbers = array(straight.x, straight.y, straight.z, share, place.x, place.y, place.z, 0.0);
    for (var i = 0u; i < 8u; i++) { result[result_start + id.x * 8u + i] = numbers[i]; }
}
