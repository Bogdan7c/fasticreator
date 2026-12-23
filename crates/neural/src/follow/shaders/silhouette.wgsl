// Шестнадцать точек предмета одним целым числом: без потерь и без похода всей картинки на
// процессор. Точка, которая не число, поднимает семнадцатый разряд: без него испорченный ответ
// выглядел бы как предмет, которого не видно.
const SPOILED = 65536u;
// Разряды порядка: у бесконечности и «не числа» они подняты все. Обычное сравнение здесь не
// годится: драйвер вправе считать, что таких чисел не бывает.
const ENDLESS = 0x7f800000u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let one = COUNT / ANSWERS;
    let answer = id.x / one;
    let first = id.x % one * POINTS;
    var word = 0u;
    for (var i = 0u; i < POINTS; i++) {
        let share = source[source_start + (first + i) * ANSWERS + answer];
        word |= select(0u, 1u, share > 0.0) << i;
        if (bitcast<u32>(share) & ENDLESS) == ENDLESS { word |= SPOILED; }
    }
    result[result_start + id.x] = f32(word);
}
