// Насколько далеко за край кадра края достроены без пропусков и сходятся ли они с самим кадром. Из
// середины расходятся лучи RAYS через точки, стоящие вдоль края поровну; четыре из них — углы.
@group(0) @binding(0) var<storage, read> canvas: array<vec4f>;
@group(0) @binding(1) var<storage, read> now_luma: array<f32>;
// Во сколько раз луч длиннее, чем до края кадра, и расхождение яркости на шве.
@group(0) @binding(2) var<storage, read_write> rays: array<vec2f>;

fn edge_point(ray: u32) -> vec2f {
    let side = RAYS / 4u;
    let along = f32(ray % side) / f32(side) - 0.5;
    let half = vec2f(0.5);
    var place = vec2f(0.0);
    switch ray / side {
        case 0u: { place = vec2f(along, -half.y); }
        case 1u: { place = vec2f(half.x, along); }
        case 2u: { place = vec2f(-along, half.y); }
        default: { place = vec2f(-half.x, -along); }
    }
    return place * vec2f(1.0, params.shape.x);
}

fn canvas_at(point: vec2f) -> vec4f {
    let shape = vec2f(1.0, params.shape.x) * (1.0 + 2.0 * MARGIN);
    let at = clamp((point / shape + 0.5) * vec2f(CANVAS), vec2f(0.0), vec2f(CANVAS - 1u));
    let place = vec2u(at);
    return canvas[place.y * CANVAS.x + place.x];
}

fn light_of(color: vec3f) -> f32 { return dot(color, vec3f(0.2126, 0.7152, 0.0722)); }

// Расхождение с кадром вокруг точки шва.
fn miss_at(edge: vec2f) -> f32 {
    let shape = vec2f(1.0, params.shape.x);
    let small = shape / vec2f(SMALL);
    let first = vec2i((edge * (1.0 - OVERLAP) / shape + 0.5) * vec2f(SMALL));
    var sum = 0.0;
    var count = 0.0;
    for (var number = 0; number < 81; number++) {
        let place = first + vec2i(number % 9, number / 9) - 4;
        if any(place < vec2i(0)) || any(place >= vec2i(SMALL)) { continue; }
        let corner = (vec2f(place) / vec2f(SMALL) - 0.5) * shape;
        // Маленькая яркость — среднее по площадке: холст берём так же.
        var color = 0.0;
        var is_full = true;
        for (var tap = 0; tap < 9; tap++) {
            let shift = (vec2f(vec2i(tap % 3, tap / 3)) + 0.5) / 3.0;
            let seen = canvas_at(corner + shift * small);
            is_full = is_full && seen.w > LEAST;
            color += light_of(seen.rgb) / max(seen.w, LEAST) / 9.0;
        }
        if !is_full { continue; }
        sum += abs(color - now_luma[u32(place.y) * SMALL.x + u32(place.x)]);
        count += 1.0;
    }
    return select(1.0, sum / max(count, 1.0), count >= 4.0);
}

@compute @workgroup_size(16)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= RAYS { return; }
    let edge = edge_point(id.x);
    let step = (1.0 + 2.0 * MARGIN) / f32(CANVAS.x) / length(edge);
    var reach = 1.0;
    while reach < 1.0 + 2.0 * MARGIN && canvas_at(edge * reach).w > LEAST {
        reach += step;
    }
    rays[id.x] = vec2f(max(reach - step, 1.0), miss_at(edge));
}
