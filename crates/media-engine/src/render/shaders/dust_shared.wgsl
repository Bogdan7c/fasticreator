// То, что одинаково знают расчёт частиц и их рисование.
struct Grain {
    place: vec3f,
    // Секунда рождения по часам расчёта.
    born: f32,
    speed: vec3f,
    // Сколько всего жить. Ноль — в этом месте никого нет.
    life: f32,
    // Секунда, когда частица села на предмет. Ноль — летит. Остальное — запас.
    landed: vec4f,
}

const TAU = 6.283185307;

// Перемешивание целых чисел: на любой видеокарте одинаковое (pcg3d, Jarzynski и Olano, 2020).
fn mixed(seed: vec3u) -> vec3u {
    var v = seed * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> vec3u(16u);
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

// Три случайных числа от нуля до единицы. `lane` — о чём спрашивают: место не должно повторять скорость.
fn chance_of(number: u32, lane: u32, seed: u32) -> vec3f {
    return vec3f(mixed(vec3u(number, lane, seed)) >> vec3u(8u)) / 16777216.0;
}
