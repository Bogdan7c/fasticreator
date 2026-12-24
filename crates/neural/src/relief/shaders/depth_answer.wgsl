// Ответ о точке по глубине вокруг неё: куда повёрнута поверхность, видна ли она и где стоит.
//
// На плоскости величина 1/z меняется по кадру линейно: из n·(луч·z) = d следует 1/z = (n·луч)/d. Поэтому наклон —
// это прямая, проведённая по соседним точкам, и делить на расстояние до них не приходится.
fn closeness(at: vec2i) -> f32 {
    let inside = vec2u(clamp(at, vec2i(0), vec2i(i32(WIDTH), i32(HEIGHT)) - 1));
    // Сеть отдаёт логарифм глубины. Слишком большие числа экспонента переполнила бы.
    return exp(-clamp(depth[depth_start + inside.y * WIDTH + inside.x].x, -40.0, 40.0));
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let at = vec2i(vec2u(id.x % WIDTH, id.x / WIDTH));
    let size = vec2f(f32(WIDTH), f32(HEIGHT));
    // Расстояние до картинки, если её ширина — единица. Первым сеть называет угол по высоте, вторым — по ширине.
    let focal = 0.5 / max(tan(lens[lens_start].y / 2.0), 1e-6);
    let ray = vec3f((vec2f(at) + 0.5 - size / 2.0) / size.x / focal, 1.0);
    var middle = 0.0;
    var slope = vec2f();
    var spread = 0.0;
    for (var y = -REACH; y <= REACH; y++) {
        for (var x = -REACH; x <= REACH; x++) {
            let near = closeness(at + vec2i(x, y));
            middle += near;
            slope += near * vec2f(f32(x), f32(y));
            spread += f32(x * x);
        }
    }
    let side = f32(2 * REACH + 1);
    middle /= side * side;
    // Сколько 1/z прибавляет на единицу луча, а не на точку картинки.
    slope = slope / spread * size.x * focal;
    let away = vec3f(slope, middle - dot(slope, ray.xy));
    // Поверхность смотрит на камеру, а вглубь — от неё.
    let straight = -away / max(length(away), 1e-30);
    let far = 1.0 / closeness(at);
    let sure = exp(depth[depth_start + id.x].y);
    let place = ray * far;
    let numbers = array(
        straight.x, straight.y, straight.z, select(0.0, 1.0, sure > SURE),
        place.x, place.y, place.z, 0.0,
    );
    for (var i = 0u; i < 8u; i++) { result[result_start + id.x * 8u + i] = numbers[i]; }
}
