// Помощники инструментов с памятью. Случайное зависит только от номеров: в любом кадре и при каждом расчёте оно то же.

// Перемешивает биты числа.
fn scrambled(value: u32) -> u32 {
    var x = value * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    return (x >> 22u) ^ x;
}

// Случайное число от нуля до единицы для места `index`; `salt` отличает одно случайное этого места от другого.
fn random(index: u32, salt: u32) -> f32 {
    return f32(scrambled(scrambled(index) ^ (salt * 2654435769u + 1u)) >> 8u) / 16777216.0;
}

fn random_pair(index: u32, salt: u32) -> vec2f {
    return vec2f(random(index, salt), random(index, salt + 7919u));
}

fn noise_corner(cell: vec3i) -> f32 {
    let mixed = scrambled(u32(cell.x) ^ scrambled(u32(cell.y) ^ scrambled(u32(cell.z))));
    return f32(mixed >> 8u) / 8388608.0 - 1.0;
}

// Плавный шум от минус единицы до единицы; узор — размером около единицы.
fn noise(place: vec3f) -> f32 {
    let cell = vec3i(floor(place));
    let part = place - floor(place);
    let soft = part * part * (3.0 - 2.0 * part);
    var sum = 0.0;
    for (var corner = 0u; corner < 8u; corner += 1u) {
        let step_ = vec3u(corner & 1u, (corner >> 1u) & 1u, corner >> 2u);
        let share = select(1.0 - soft, soft, step_ == vec3u(1u));
        sum += noise_corner(cell + vec3i(step_)) * share.x * share.y * share.z;
    }
    return sum;
}

// Завихрения: течение, которое нигде не сходится в точку и не разбегается из неё. `time` меняет узор.
fn swirl(place: vec2f, time: f32) -> vec2f {
    let near = 0.05;
    let down = noise(vec3f(place + vec2f(0.0, near), time)) - noise(vec3f(place - vec2f(0.0, near), time));
    let right = noise(vec3f(place + vec2f(near, 0.0), time)) - noise(vec3f(place - vec2f(near, 0.0), time));
    return vec2f(down, -right) / (2.0 * near);
}
