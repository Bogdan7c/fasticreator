// Мозаика вдоль одной оси: вся клетка получает свой средний свет. Среднее, а не одна точка из середины, иначе
// клетки мерцали бы на каждом движении.
struct Params {
    // Ось: по горизонтали или по вертикали.
    direction: vec2f,
    size: f32,
}

// Столько мест клетки читается. Каждое чтение попадает между двумя пикселями и берёт оба, поэтому клетка до 32
// пикселей усредняется целиком, а в крупной места стоят равномерно.
const LOOKS = 16.0;

fn area(picture: LightPicture, at: Place, p: Params) -> Light {
    let block = max(p.size, 1.0);
    let place = dot(at.uv / at.texel, p.direction);
    let start = floor(place / block) * block;
    // Последняя клетка обрезана краем картинки: за ним читать нечего.
    let end = min(start + block, dot(1.0 / at.texel, p.direction));
    let across = at.uv * (1.0 - p.direction);
    var total = Light(0.0);
    for (var number = 0.0; number < LOOKS; number += 1.0) {
        let along = mix(start, end, (number + 0.5) / LOOKS);
        total += look(picture, across + along * at.texel * p.direction);
    }
    return total / LOOKS;
}
