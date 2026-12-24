fn moved(index: u32) -> vec4f { return flow[flow_start + index]; }
fn write_known(at: u32, id: vec2u, time: f32, seen: vec2f, flow: vec4f) {
    // Прошлый блок видел картинку вдвое мельче.
    let place = (vec2f(id) + 0.5) * 0.5 - 0.5;
    let near = rough_at(place, 1u);
    let far = rough_at(place, 2u);
    let last = rough_at(place, 3u);
    write(at + 12u, vec4f(seen, time, near.x));
    write(at + 16u, vec4f(near.yzw, far.x));
    write(at + 20u, vec4f(far.yzw, last.x));
    write(at + 24u, flow / f32(SCALE));
}
