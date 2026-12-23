const LUMA = vec3f(0.2126, 0.7152, 0.0722);

// Общая перемена света: середина разностей по всей поверхности. Рука закрывает меньше половины и
// середину не сдвинет.
@compute @workgroup_size(64)
fn count_bins(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE || !is_known(id.x) { return; }
    let away = clamp(dot(difference(id.x), LUMA) * 0.5 + 0.5, 0.0, 1.0);
    atomicAdd(&bins[min(u32(away * f32(BINS)), BINS - 1u)], 1u);
}

@compute @workgroup_size(1)
fn find_middle() {
    var whole = 0u;
    for (var bin = 0u; bin < BINS; bin++) { whole += atomicLoad(&bins[bin]); }
    var passed = 0u;
    var middle = 0.0;
    for (var bin = 0u; bin < BINS; bin++) {
        passed += atomicLoad(&bins[bin]);
        if passed * 2u >= whole {
            middle = ((f32(bin) + 0.5) / f32(BINS) - 0.5) * 2.0;
            break;
        }
    }
    for (var cell = 0u; cell < CELLS_ALL; cell++) { light[cell] = vec4f(vec3f(middle), 1.0); }
}

// Местный свет: среднее по точкам, похожим на чистые, у клетки и её соседей.
@compute @workgroup_size(8, 8)
fn gather(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(CELLS)) { return; }
    let size = SIDE / CELLS;
    var sum = vec4f();
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let cell = vec2i(id.xy) + vec2i(x, y);
            if any(cell < vec2i(0)) || any(cell >= vec2i(i32(CELLS))) { continue; }
            let weight = exp(-0.35 * f32(x * x + y * y));
            for (var part = 0u; part < 64u; part++) {
                let inside = vec2u(part % 8u, part / 8u) * size / 8u + size / 16u;
                let at = vec2u(cell) * size + inside;
                let point = at.y * SIDE + at.x;
                if !is_known(point) { continue; }
                let away = difference(point);
                let off = abs(away - light_at(vec2f(at) + 0.5));
                if max(off.x, max(off.y, off.z)) < params.near { sum += vec4f(away, 1.0) * weight; }
            }
        }
    }
    let cell = id.y * CELLS + id.x;
    let known = light[params.half * CELLS_ALL + cell];
    // Клетку закрыли целиком: свет на ней прежний.
    let next = select(known, vec4f(sum.rgb / max(sum.w, 1e-6), 1.0), sum.w > 4.0);
    light[(1u - params.half) * CELLS_ALL + cell] = next;
}

// Прибавка к обоим цветам в пользу прежнего света: на чёрном множитель не виден.
const HOLD = 1.0;
const WEIGHINGS = 5;

// Во сколько раз клетка светлее обычного. Разности для этого мало: свет умножает, и на светлых
// местах поверхности перемена больше, чем на тёмных.
@compute @workgroup_size(8, 8)
fn weigh(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= vec2u(CELLS)) { return; }
    let size = SIDE / CELLS;
    let cell = id.y * CELLS + id.x;
    let shift = light[params.half * CELLS_ALL + cell].rgb;
    var gain = vec3f(1.0);
    for (var pass_number = 0; pass_number <= WEIGHINGS; pass_number++) {
        // Сравниваем средние: смаз и мягкость их не меняют, а отдельные точки меняют.
        var lit = vec4f(HOLD);
        var usual = vec4f(HOLD);
        var clean = vec4f();
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                let near = vec2i(id.xy) + vec2i(x, y);
                if any(near < vec2i(0)) || any(near >= vec2i(i32(CELLS))) { continue; }
                let weight = exp(-0.35 * f32(x * x + y * y));
                for (var part = 0u; part < 64u; part++) {
                    let at = vec2u(near) * size + vec2u(part % 8u, part / 8u) * size / 8u + size / 16u;
                    let point = at.y * SIDE + at.x;
                    if !is_known(point) { continue; }
                    let own = plate[point].rgb;
                    let now = unpack4x8unorm(views[params.start + point]).rgb;
                    clean += vec4f(own, 1.0) * weight;
                    // Рука и тень от неё с чистой поверхностью не сходятся ни при каком свете.
                    // На ярком свету и обычные расхождения ярче.
                    let off = abs(now - own * gain) / max(gain, vec3f(0.3));
                    if pass_number > 0 && max(off.x, max(off.y, off.z)) > params.near { continue; }
                    lit += vec4f(now, 1.0) * weight;
                    usual += vec4f(own, 1.0) * weight;
                }
            }
        }
        if pass_number == 0 {
            // Начинаем с разности: руку она уже отсеяла.
            let tone = clean.rgb / max(clean.w, 1e-6);
            gain = max((tone + shift + 0.02) / (tone + 0.02), vec3f(0.0));
        } else {
            // Там, где у поверхности почти нет какого-то цвета, свет в нём не измерить: берём общий.
            let whole = dot(lit.rgb, LUMA) / dot(usual.rgb, LUMA);
            let is_seen = smoothstep(vec3f(0.25), vec3f(0.5), usual.rgb / usual.w);
            gain = mix(vec3f(whole), lit.rgb / usual.rgb, is_seen);
        }
    }
    light[(1u - params.half) * CELLS_ALL + cell] = vec4f(gain, 1.0);
}
