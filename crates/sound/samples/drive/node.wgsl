fn bent(value: f32) -> f32 {
    return value / (1.0 + abs(value));
}

fn run(channel: u32) {
    var last = smooth(0u, channel);
    for (var frame = 0u; frame < frames; frame++) {
        let share = 1.0 - exp(-6.2831855 * tone(frame) / rate);
        last += (bent(input(frame, channel) * amount(frame)) - last) * share;
        put(frame, channel, last * level(frame));
    }
    set_smooth(0u, channel, last);
}
