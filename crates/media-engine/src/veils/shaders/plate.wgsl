// Чистая поверхность: у каждой точки — середина по всем просмотренным кадрам и обычный разброс.
@group(0) @binding(0) var<storage, read> views: array<u32>;
@group(0) @binding(1) var<storage, read_write> plate: array<vec4f>;

struct Params { count: u32 }
var<immediate> params: Params;

fn sorted_middle(numbers: ptr<function, array<f32, MOST>>, count: u32) -> f32 {
    for (var i = 1u; i < count; i++) {
        let taken = (*numbers)[i];
        var j = i;
        while j > 0u && (*numbers)[j - 1u] > taken {
            (*numbers)[j] = (*numbers)[j - 1u];
            j--;
        }
        (*numbers)[j] = taken;
    }
    return ((*numbers)[count / 2u] + (*numbers)[(count - 1u) / 2u]) * 0.5;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE { return; }
    var seen: array<vec3f, MOST>;
    var count = 0u;
    for (var view = 0u; view < params.count; view++) {
        let color = unpack4x8unorm(views[view * SIDE * SIDE + id.x]);
        if color.a > 0.5 {
            seen[count] = color.rgb;
            count++;
        }
    }
    if count < 3u {
        // Точку почти не видели: какая она, неизвестно, и закрытой её не считаем.
        plate[id.x] = vec4f(0.0, 0.0, 0.0, -1.0);
        return;
    }
    var middle = vec3f();
    var numbers: array<f32, MOST>;
    for (var channel = 0u; channel < 3u; channel++) {
        for (var i = 0u; i < count; i++) { numbers[i] = seen[i][channel]; }
        middle[channel] = sorted_middle(&numbers, count);
    }
    for (var i = 0u; i < count; i++) {
        let away = abs(seen[i] - middle);
        numbers[i] = max(away.x, max(away.y, away.z));
    }
    plate[id.x] = vec4f(middle, sorted_middle(&numbers, count));
}
