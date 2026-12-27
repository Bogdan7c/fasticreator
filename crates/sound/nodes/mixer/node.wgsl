fn sound(frame: u32, channel: u32) -> f32 {
    return first(frame, channel) * first_level(frame)
        + second(frame, channel) * second_level(frame)
        + third(frame, channel) * third_level(frame)
        + fourth(frame, channel) * fourth_level(frame);
}
