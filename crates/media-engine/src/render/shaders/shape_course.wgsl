// Какая доля линии пройдена в каждой точке рядом с ней. Каждый кусок пути красит полосу вокруг себя;
// лишнее потом обрежет сама линия.
struct Step {
    // Начало и конец куска в пикселях картинки.
    ends: vec4f,
    // Доля линии в начале и в конце, ширина полосы в каждую сторону.
    course: vec4f,
}

struct Steps {
    // Размер картинки.
    size: vec4f,
    list: array<Step>,
}

@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> steps: Steps;

struct StepFragment {
    @builtin(position) position: vec4f,
    @location(0) share: f32,
}

@vertex
fn place_step(@builtin(vertex_index) vertex: u32) -> StepFragment {
    let step = steps.list[vertex / 6u];
    let corner = quad_corner(vertex % 6u) * 2.0 - 1.0;
    let way = step.ends.zw - step.ends.xy;
    let whole = max(length(way), 1e-4);
    let toward = way / whole;
    let aside = vec2f(-toward.y, toward.x);
    let half_width = step.course.z;
    // Полоса длиннее самого куска: иначе снаружи поворота остался бы непокрытый клин.
    let along = whole / 2.0 + corner.x * (whole / 2.0 + half_width);
    let at = (step.ends.xy + toward * along + aside * corner.y * half_width) / steps.size.xy;
    let share = mix(step.course.x, step.course.y, along / whole);
    return StepFragment(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), share);
}

@fragment
fn paint_step(input: StepFragment) -> @location(0) vec4f {
    return vec4f(clamp(input.share, 0.0, 1.0), 0.0, 0.0, 1.0);
}
