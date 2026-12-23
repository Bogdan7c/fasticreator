// Изменения двух эффектов над одной картинкой складываются — в ступенях яркости: «светлее на
// ступень» и «темнее на ступень» гасят друг друга, а затемнения не проваливаются ниже чёрного.

// Темнее этого света ступени теряют смысл: счёт плавно переходит на обычное сложение, иначе два
// приподнятых чёрных превратились бы в светлое пятно. Это на пять ступеней темнее серого.
const DARKEST_STOP: f32 = 0.005;

// Знак сохраняется: отрицательные числа — это цвета вне охвата.
fn to_stops(light: vec3f) -> vec3f { return asinh(light / (2.0 * DARKEST_STOP)); }
fn from_stops(stops: vec3f) -> vec3f { return 2.0 * DARKEST_STOP * sinh(stops); }

fn pixel(color: Light, earlier: Light, untouched: Light, at: Place) -> Light {
    let alpha = clamp(earlier.a + color.a - untouched.a, 0.0, 1.0);
    if untouched.a <= 0.0 {
        // Здесь было пусто, менять нечего: видно то, что появилось.
        let appeared = max(earlier.a + color.a, 0.0001);
        return premultiplied((earlier.rgb + color.rgb) / appeared, alpha);
    }
    let before = to_stops(straight(untouched));
    let sum = to_stops(straight(earlier)) + to_stops(straight(color)) - before;
    return premultiplied(from_stops(sum), alpha);
}
