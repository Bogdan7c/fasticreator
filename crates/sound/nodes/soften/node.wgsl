fn sound(frame: u32, channel: u32) -> f32 {
    let side = i32(reach(frame));
    let whole = f32(side + 1);
    var sum = 0.0;
    for (var step = -side; step <= side; step++) {
        let weight = (whole - f32(abs(step))) / (whole * whole);
        sum += input_at(i32(frame) + step, channel) * weight;
    }
    return sum;
}
