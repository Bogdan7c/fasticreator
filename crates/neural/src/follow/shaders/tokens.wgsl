// Метки сети как есть, за ними точки подсказки: место точки и её вид.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let token = id.x / WIDTH;
    let channel = id.x % WIDTH;
    if token < MARKS {
        result[result_start + id.x] = marks[id.x];
        return;
    }
    let point = points_start + (token - MARKS) * POINT;
    // Виды идут от минус единицы: у пустой точки места нет.
    let kind = u32(i32(points[point + 2u]) + 1i);
    var number = kinds[kind * WIDTH + channel];
    if kind > 0u {
        let half = WIDTH / 2u;
        let at = vec2f(points[point], points[point + 1u]) * 2.0 - 1.0;
        let along = vec2f(directions[channel % half], directions[half + channel % half]);
        let angle = dot(at, along) * 6.283185307179586;
        number += select(cos(angle), sin(angle), channel < half);
    }
    result[result_start + id.x] = number;
}
