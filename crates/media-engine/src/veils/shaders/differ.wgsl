// Во сколько раз точка отличается от чистой сильнее, чем бывает обычно: по 16 на единицу.
fn smooth_pair(point: vec2i) -> array<vec3f, 2> {
    var now = vec3f();
    var clean = vec3f();
    var whole = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(point + vec2i(x, y), vec2i(0), vec2i(i32(SIDE) - 1));
            let index = u32(at.y) * SIDE + u32(at.x);
            if !is_known(index) { continue; }
            let weight = exp(-0.5 * f32(x * x + y * y));
            now += unpack4x8unorm(views[params.start + index]).rgb * weight;
            clean += plate[index].rgb * weight;
            whole += weight;
        }
    }
    return array(now / max(whole, 1e-6), clean / max(whole, 1e-6));
}

// Насколько поверхность пестра рядом: на резком рисунке и малый сдвиг даёт разницу.
fn detail(point: vec2i) -> f32 {
    var low = vec3f(1.0);
    var high = vec3f(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = clamp(point + vec2i(x, y), vec2i(0), vec2i(i32(SIDE) - 1));
            let color = plate[u32(at.y) * SIDE + u32(at.x)];
            if color.w < 0.0 { continue; }
            low = min(low, color.rgb);
            high = max(high, color.rgb);
        }
    }
    let spread = max(high - low, vec3f(0.0));
    return max(spread.x, max(spread.y, spread.z));
}

fn strangeness(index: u32) -> u32 {
    if !is_known(index) { return 0u; }
    let point = vec2i(i32(index % SIDE), i32(index / SIDE));
    let pair = smooth_pair(point);
    let away = abs(pair[0] - pair[1] - light_at(vec2f(point) + 0.5));
    let usual = max(plate[index].w * 1.5, 0.012) + detail(point) * 0.15;
    return u32(clamp(max(away.x, max(away.y, away.z)) / usual * 16.0, 0.0, 255.0));
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= SIDE * SIDE / 4u { return; }
    var word = 0u;
    for (var i = 0u; i < 4u; i++) { word |= strangeness(id.x * 4u + i) << (i * 8u); }
    answer[id.x] = word;
}
