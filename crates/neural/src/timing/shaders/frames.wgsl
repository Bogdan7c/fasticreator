// Нарезает звук на окна по WINDOW отсчётов через HOP и дополняет их нулями до ширины, кратной
// восьми: так первая свёртка становится обычным полносвязным слоем.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= FRAMES * WIDE { return; }
    let step = id.x % WIDE;
    let at = id.x / WIDE * HOP + step;
    let is_sound = step < WINDOW && at < SAMPLES;
    result[result_start + id.x] = select(0.0, sound[sound_start + min(at, SAMPLES - 1u)], is_sound);
}
