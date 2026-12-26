// Описание копий клипа: его читают и рисование (`copies.wgsl`), и проход, который считает формулы. Поля те же,
// что у `Parameters` в `render/copies.rs`.
struct Copies {
    // Точка клипа → холст, вместе с глубиной.
    onto: array<vec4f, 3>,
    // Видимая часть картинки: левый верхний и правый нижний углы.
    visible: vec4f,
    // Стороны картинки в пикселях проекта; есть ли своя маска; зерно случайности.
    sides: vec4f,
    // Вид расстановки: 0 — сетка, 1 — круг, 2 — вдоль фигуры, 3 — внутри неё; число копий, их в строке, строк.
    arranged: vec4f,
    // Сетка: шаг по сторонам и середина. Круг: радиус, начало, дуга в градусах, поворот вслед за местом.
    // Вдоль фигуры: сдвиг долей её длины, сама длина, замкнута ли, поворот вслед за линией.
    course: vec4f,
    // Чужая фигура среди `numbers`: место первого отрезка, их число, место первой длины.
    guide: vec4f,
    // Сдвиг каждой и сдвиг каждой следующей.
    offsets: vec4f,
    // Поворот в градусах, размер, видимость: у каждой, у каждой следующей и случайный разброс.
    each: vec4f,
    next: vec4f,
    scatter: vec4f,
    scatter_offset: vec4f,
    // Числа формул: сначала описания записанных движений и входы, потом сами записи.
    numbers: array<vec4f>,
}

fn number_at(place: u32) -> f32 { return copies.numbers[place / 4u][place % 4u]; }

// Чужая ручка в другой момент. В описании — секунда первой записи, шаг, номер последней и место первой.
fn course_at(described: u32, seconds: f32) -> f32 {
    let course = copies.numbers[described / 4u];
    let place = clamp((seconds - course.x) / course.y, 0.0, course.z);
    let first = u32(course.w);
    let one = number_at(first + u32(floor(place)));
    return mix(one, number_at(first + u32(ceil(place))), fract(place));
}
