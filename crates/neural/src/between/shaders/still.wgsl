// Первый блок ещё не знает, что куда сдвинулось.
fn moved(index: u32) -> vec4f { return vec4f(0.0); }
fn write_known(at: u32, id: vec2u, time: f32, seen: vec2f, flow: vec4f) {
    write(at + 12u, vec4f(seen, time, 0.0));
}
