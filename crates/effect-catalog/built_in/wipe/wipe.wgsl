// Край идёт через кадр и открывает следующий клип.
struct Params {
    angle: f32,
    softness: f32,
}

fn pixel(outgoing: Screen, incoming: Screen, at: Place, p: Params) -> Screen {
    // Считаем в высотах кадра, иначе на широком кадре угол исказится.
    let frame = vec2f(at.texel.y / at.texel.x, 1.0);
    let heading = vec2f(-cos(p.angle), -sin(p.angle));
    let half_way = 0.5 * dot(frame, abs(heading));
    let place = dot((at.uv - 0.5) * frame, heading);
    // Резкий край сглажен на одну точку.
    let softness = max(p.softness * half_way, 0.5 * at.texel.y);
    // На концах пути размытый край целиком за кадром.
    let edge = mix(-half_way - softness, half_way + softness, at.progress);
    return mix(incoming, outgoing, smoothstep(edge - softness, edge + softness, place));
}
