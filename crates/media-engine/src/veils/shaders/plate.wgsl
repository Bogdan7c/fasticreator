// Чистая поверхность: какой точка бывает и насколько обычно отличается сама от себя.
//
// `middle_of` берёт середину по всем кадрам. `most_usual` — самое частое повторение: стена каждый
// раз одного цвета, а прохожие разные, поэтому её узнают, даже если закрыта она чаще, чем открыта.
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

// Настолько цвет одной точки в разных кадрах может отличаться.
const ALIKE = 0.06;

@compute @workgroup_size(64)
fn most_usual(@builtin(global_invocation_id) id: vec3u) {
    // Середина уже посчитана: точка, которую почти не видели, так и остаётся неизвестной.
    if id.x >= SIDE * SIDE || plate[id.x].w < 0.0 { return; }
    var seen: array<vec3f, MOST>;
    var count = 0u;
    for (var view = 0u; view < params.count; view++) {
        let color = unpack4x8unorm(views[view * SIDE * SIDE + id.x]);
        if color.a > 0.5 {
            seen[count] = color.rgb;
            count++;
        }
    }
    var best = 0u;
    var best_alike = 0u;
    for (var i = 0u; i < count; i++) {
        var alike = 0u;
        for (var j = 0u; j < count; j++) {
            let away = abs(seen[i] - seen[j]);
            if max(away.x, max(away.y, away.z)) < ALIKE { alike++; }
        }
        if alike > best_alike {
            best = i;
            best_alike = alike;
        }
    }
    // Ничего не повторяется: поверхность меняется сама, и середина честнее. Её разброс и скажет об
    // этом.
    if best_alike * 4u < count || best_alike < 3u { return; }
    var sum = vec3f();
    for (var j = 0u; j < count; j++) {
        let away = abs(seen[best] - seen[j]);
        if max(away.x, max(away.y, away.z)) < ALIKE { sum += seen[j]; }
    }
    let color = sum / f32(best_alike);
    var spread = 0.0;
    for (var j = 0u; j < count; j++) {
        let away = abs(seen[best] - seen[j]);
        if max(away.x, max(away.y, away.z)) < ALIKE {
            let off = abs(color - seen[j]);
            spread += max(off.x, max(off.y, off.z));
        }
    }
    plate[id.x] = vec4f(color, spread / f32(best_alike));
}

@compute @workgroup_size(64)
fn middle_of(@builtin(global_invocation_id) id: vec3u) {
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
