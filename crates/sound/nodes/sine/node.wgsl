fn sound(frame: u32, channel: u32) -> f32 {
    let count = u32(voices(frame));
    let first = frequency_phase(frame);
    let apart = spread_phase(frame);
    var sum = 0.0;
    for (var voice = 0u; voice < count; voice++) {
        sum += sine(first + apart * voice);
    }
    return sum / f32(count) * level(frame);
}
