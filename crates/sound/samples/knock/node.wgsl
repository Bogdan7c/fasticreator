// Каждый удар — затухающий тон и щепотка шума. Памяти нет: звук удара зависит только от его возраста, поэтому
// с любого места он звучит одинаково.
fn one(index: u32, frame: u32) -> f32 {
    let age = hit_age(index, frame);
    if age < 0 { return 0.0; }
    let seconds = f32(age) / rate;
    let left = max(1.0 - seconds / decay(frame), 0.0);
    let turns = seconds * pitch(frame);
    let tone = sine(u32((turns - floor(turns)) * 4294967296.0));
    let brightness = min(hit_strength(index), 1.0) * 0.3 * left * left;
    let grain = noise(seed() ^ hit_seed(index), u32(age)) * brightness;
    return (tone + grain) * left * left * left * hit_strength(index);
}

fn sound(frame: u32, channel: u32) -> f32 {
    var sum = 0.0;
    for (var index = 0u; index < hits(); index++) { sum += one(index, frame); }
    return sum * level(frame);
}
