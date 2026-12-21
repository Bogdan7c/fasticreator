// Переход между двумя холстами. slots[0]: номер перехода (TransitionKind), прогресс 0..1,
// отношение ширины к высоте.
fn outgoing(uv: vec2f) -> vec4f { return inside(uv) * textureSampleLevel(first_input, linear_sampler, uv, 0.0); }
fn incoming(uv: vec2f) -> vec4f { return inside(uv) * textureSampleLevel(second_input, linear_sampler, uv, 0.0); }
fn inside(uv: vec2f) -> f32 { return select(0.0, 1.0, all(uv >= vec2f(0.0)) && all(uv <= vec2f(1.0))); }

fn through(uv: vec2f, color: vec3f, progress: f32) -> vec4f {
    if progress < 0.5 {
        let source = outgoing(uv);
        return mix(source, vec4f(color * source.a, source.a), progress * 2.0);
    }
    let source = incoming(uv);
    return mix(vec4f(color * source.a, source.a), source, progress * 2.0 - 1.0);
}

fn soft_dissolve(uv: vec2f, progress: f32) -> vec4f {
    let radius = 0.03 * sin(progress * 3.14159265);
    var from_total = vec4f(0.0);
    var to_total = vec4f(0.0);
    for (var y = -3; y <= 3; y++) {
        for (var x = -3; x <= 3; x++) {
            let position = clamp(uv + vec2f(f32(x), f32(y) * params.slots[0].z) * radius / 3.0, vec2f(0.0), vec2f(1.0));
            from_total += outgoing(position);
            to_total += incoming(position);
        }
    }
    return mix(from_total, to_total, smoothstep(0.0, 1.0, progress)) / 49.0;
}

@fragment
fn transition(input: Fragment) -> @location(0) vec4f {
    let uv = input.uv;
    let progress = params.slots[0].y;
    switch u32(params.slots[0].x) {
        case 1u: { return through(uv, vec3f(0.0), progress); }
        case 2u: { return through(uv, vec3f(1.0), progress); }
        case 3u: { return select(outgoing(uv), incoming(uv), uv.x > 1.0 - progress); }
        case 4u: { return select(outgoing(uv), incoming(uv), uv.x < progress); }
        case 5u: { return outgoing(uv + vec2f(progress, 0.0)) + incoming(uv + vec2f(progress - 1.0, 0.0)); }
        case 6u: { return outgoing(uv - vec2f(progress, 0.0)) + incoming(uv - vec2f(progress - 1.0, 0.0)); }
        case 7u: { return outgoing(uv + vec2f(0.0, progress)) + incoming(uv + vec2f(0.0, progress - 1.0)); }
        case 8u: {
            let from_center = (uv - 0.5) * vec2f(params.slots[0].z, 1.0);
            let reach = length(vec2f(params.slots[0].z, 1.0)) * 0.5 * progress;
            return mix(incoming(uv), outgoing(uv), smoothstep(reach - 0.01, reach + 0.01, length(from_center)));
        }
        case 9u: { return mix(outgoing((uv - 0.5) / (1.0 + progress) + 0.5), incoming(uv), smoothstep(0.3, 1.0, progress)); }
        case 10u: { return soft_dissolve(uv, progress); }
        default: { return mix(outgoing(uv), incoming(uv), progress); }
    }
}
