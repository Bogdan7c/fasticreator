fn sound(frame: u32, channel: u32) -> f32 {
    return input(frame, channel) * level(frame);
}
