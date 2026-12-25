// Счёт формул на видеокарте. Перевод `numbers.rs`: менять можно только вместе.
fn formula_divide(top: f32, bottom: f32) -> f32 {
    // Делитель подменяется до деления: на ноль не делит даже ветка, ответ которой не нужен.
    let is_zero = bottom == 0.0;
    return select(top / select(bottom, 1.0, is_zero), 0.0, is_zero);
}

fn formula_sqrt(value: f32) -> f32 {
    return sqrt(max(value, 0.0));
}

fn formula_sin(angle: f32) -> f32 {
    let half_turns = floor(angle * 0.31830987 + 0.5);
    let near = ((angle - half_turns * 3.140625) - half_turns * 9.6702576e-4) - half_turns * 6.277114e-7;
    let square = near * near;
    let series = 0.008333331 + square * (-1.9840874e-4 + square * (2.7525562e-6 + square * -2.3889859e-8));
    let value = near + near * square * (-0.16666667 + square * series);
    let is_odd = half_turns - 2.0 * floor(half_turns * 0.5);
    return select(0.0, value * (1.0 - 2.0 * is_odd), abs(angle) < 4194304.0);
}

fn formula_exp(power: f32) -> f32 {
    let limited = clamp(power, -87.0, 88.0);
    let doublings = floor(limited * 1.442695 + 0.5);
    let near = (limited - doublings * 0.6933594) - doublings * -2.1219444e-4;
    let part = 1.0 + near * (1.0 + near * (0.5 + near * (0.16666667 + near * (0.041666485 + near * 0.008333))));
    return part * bitcast<f32>(u32(i32(doublings) + 127) << 23u);
}

fn formula_ln(value: f32) -> f32 {
    let bits = bitcast<u32>(max(value, 1.1754944e-38));
    let whole = bitcast<f32>((bits & 0x007FFFFFu) | 0x3F800000u);
    let is_far = whole > 1.4142135;
    let part = select(whole, whole * 0.5, is_far);
    let doublings = f32(i32(bits >> 23u) - 127) + select(0.0, 1.0, is_far);
    let share = (part - 1.0) / (part + 1.0);
    let square = share * share;
    let series = 1.0 + square * (0.33333334 + square * (0.2 + square * (0.14285715 + square * 0.11111111)));
    return select(0.0, doublings * 0.6931472 + 2.0 * share * series, value > 0.0);
}

fn formula_atan2(y: f32, x: f32) -> f32 {
    let across = abs(x);
    let up = abs(y);
    let is_steep = up > across;
    let ratio = formula_divide(select(up, across, is_steep), select(across, up, is_steep));
    let square = ratio * ratio;
    let flat = ratio * (0.99997726 + square * (-0.33262347 + square * (0.19354346 + square * (-0.11643287 + square * (0.05265332 + square * -0.0117212)))));
    let turned = select(flat, 1.5707964 - flat, is_steep);
    let around = select(turned, 3.1415927 - turned, x < 0.0);
    return select(around, -around, y < 0.0);
}

fn formula_rand(place: f32, seed: f32) -> f32 {
    let place_bits = select(bitcast<u32>(place), 0u, place == 0.0);
    let seed_bits = select(bitcast<u32>(seed), 0u, seed == 0.0);
    var mixed = (place_bits * 0x9E3779B1u) ^ (seed_bits * 0x85EBCA77u);
    mixed ^= mixed >> 15u;
    mixed *= 0x2C1B3C6Du;
    mixed ^= mixed >> 12u;
    mixed *= 0x297A2D39u;
    mixed ^= mixed >> 15u;
    return bitcast<f32>((mixed >> 9u) | 0x3F800000u) - 1.0;
}

fn formula_finish(value: f32) -> f32 {
    let power = bitcast<u32>(value) & 0x7F800000u;
    return select(value, 0.0, power == 0x7F800000u || power == 0u);
}
