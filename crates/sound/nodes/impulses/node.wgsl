fn sound(frame: u32, channel: u32) -> f32 {
    var sum = 0.0;
    for (var index = 0u; index < hits(); index++) {
        if hit_age(index, frame) == 0 { sum += hit_strength(index); }
    }
    return sum * level(frame);
}
