fn run(channel: u32) {
    for (var frame = 0u; frame < frames; frame++) {
        let at = i32(frame);
        let back = max(i32(round(time(frame) * rate)), 1);
        let past = line(at - back, channel);
        let fresh = input(frame, channel);
        set_line(at, channel, fresh + past * feedback(frame));
        let share = mix(frame);
        put(frame, channel, fresh * (1.0 - share) + past * share);
    }
}
