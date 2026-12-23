// Следующий клип появляется в растущем круге.
struct Params {
    center: vec2f,
    softness: f32,
}

fn pixel(outgoing: Screen, incoming: Screen, at: Place, p: Params) -> Screen {
    let frame = vec2f(at.texel.y / at.texel.x, 1.0);
    // Круг обязан дойти до самого дальнего угла.
    let farthest = length(max(p.center, 1.0 - p.center) * frame);
    let softness = max(p.softness * 0.5 * farthest, 0.5 * at.texel.y);
    let edge = mix(-softness, farthest + softness, at.progress);
    let place = length((at.uv - p.center) * frame);
    return mix(incoming, outgoing, smoothstep(edge - softness, edge + softness, place));
}
