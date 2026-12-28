const COPIES = 3u;
// Треть оборота: копии качаются по очереди.
const THIRD = 0x55555555u;

// Значение между вторым и третьим отсчётом по гладкой кривой через все четыре.
fn between(near: vec4f, part: f32) -> f32 {
    let slope = (near.z - near.x) * 0.5;
    let bend = near.x - 2.5 * near.y + 2.0 * near.z - 0.5 * near.w;
    let twist = 0.5 * (near.w - near.x) + 1.5 * (near.y - near.z);
    return near.y + part * (slope + part * (bend + part * twist));
}

fn sound(frame: u32, channel: u32) -> f32 {
    let middle = i32(0.011 * rate);
    let reach = 0.0035 * rate * depth(frame);
    // Каждый второй канал качается на четверть оборота позже соседа: звук расходится вширь.
    let side = select(0.0, width(frame), channel % 2u == 1u);
    var wet = 0.0;
    for (var copy = 0u; copy < COPIES; copy++) {
        let sway = sine(speed_phase(frame) + THIRD * copy + u32(side * 1073741824.0)) * reach;
        let whole = floor(sway);
        let place = i32(frame) - middle - i32(whole);
        let near = vec4f(input_at(place + 1, channel), input_at(place, channel), input_at(place - 1, channel), input_at(place - 2, channel));
        wet += between(near, sway - whole);
    }
    return input(frame, channel) * (1.0 - mix(frame)) + wet * 0.57735026 * mix(frame);
}
