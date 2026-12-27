// Звук между отсчётами: веса соседей на расстоянии в полшага, полтора, два с половиной и три с половиной.
const BETWEEN = vec4f(0.6265926, -0.1718289, 0.067296, -0.0220598);
// Как из изогнутого звука, взятого вдвое чаще, выбрать каждый второй отсчёт: веса самого отсчёта и соседей по полшага.
// Чуть приподнятый верх возвращает то, что съело усреднение.
const PICK = array<f32, 5>(0.6248536, 0.2930525, -0.0478247, -0.1267627, 0.0691081);
// Точек вдвое более частого звука вокруг отсчёта: от пяти полушагов назад до четырёх вперёд.
const POINTS = 10u;

fn halfway(frame: i32, channel: u32) -> f32 {
    let before = vec4f(input_at(frame, channel), input_at(frame - 1, channel), input_at(frame - 2, channel), input_at(frame - 3, channel));
    let after = vec4f(input_at(frame + 1, channel), input_at(frame + 2, channel), input_at(frame + 3, channel), input_at(frame + 4, channel));
    return dot(before + after, BETWEEN);
}

fn bow(sample: f32, push: f32) -> f32 { return sqrt(1.0 + push * sample * sample); }

fn sound(frame: u32, channel: u32) -> f32 {
    let push = 8.0 * amount(frame);
    let here = i32(frame);
    var near: array<f32, 10>;
    for (var point = 0u; point < POINTS / 2u; point++) {
        near[2u * point] = halfway(here + i32(point) - 3, channel);
        near[2u * point + 1u] = input_at(here + i32(point) - 2, channel);
    }
    var pick = PICK;
    var shaped = 0.0;
    for (var point = 1u; point < POINTS; point++) {
        // Мягкий изгиб, усреднённый по пути от точки к точке. Среднее берётся без деления на разность, поэтому
        // точности хватает и на ровном звуке.
        let before = near[point - 1u];
        let now = near[point];
        let along = (before + now) / (bow(before, push * push) + bow(now, push * push));
        shaped += along * pick[abs(i32(point) - 5)];
    }
    let loud = shaped * sqrt(1.0 + push * push);
    let dry = input(frame, channel);
    return (dry + (loud - dry) * mix(frame)) * level(frame);
}
