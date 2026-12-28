// Громкость голоса с местом `pan` в этом канале: мощность каналов вместе постоянна.
fn panned(pan: f32, channel: u32) -> f32 {
    if channels == 1u { return 1.0; }
    if channel == 0u { return sqrt(1.0 - clamp(pan, -1.0, 1.0)); }
    if channel == 1u { return sqrt(1.0 + clamp(pan, -1.0, 1.0)); }
    return 0.0;
}

fn sound(frame: u32, channel: u32) -> f32 {
    let own = input(frame, channel);
    if channels == 1u { return own; }
    let other = input(frame, 1u - channel);
    let middle = (own + other) * 0.5;
    let side = (own - other) * 0.5 * width(frame);
    return (middle + side) * panned(pan(frame), channel);
}
