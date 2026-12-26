// Рисует частицы из их состояния в видеопамяти: по четырёхугольнику на место.
// Поля те же, что у `Parameters` в `render/dust.rs`.
struct Look {
    // Половины холста в пикселях проекта, точек холста на пиксель, секунда часов расчёта.
    canvas: vec4f,
    // Мест, сколько всего родилось, зерно, вид частицы.
    count: vec4u,
    // Сколько секунд прошло после последнего шага, выдержка, расстояние до глаза, половина толщины облака.
    clock: vec4f,
    // Размер, его разброс, доля к концу жизни, вытянутость в секундах пути.
    size: vec4f,
    // Доли жизни на появление и уход, вращение в радианах, кувырки.
    life: vec4f,
    // Мягкость края, размытие от глубины, непрозрачность; цвет: 0 — по жизни, 1 — у каждой свой.
    edge: vec4f,
    // Картинка частицы на своём холсте: середина и половины сторон, в долях.
    picture: vec4f,
    // Есть ли кому закрывать дальних, где в толще он стоит, как далеко от него уже дальние.
    hidden: vec4f,
    // Точка облака → место в картинке того, кто закрывает.
    to_hider: array<vec4f, 3>,
    colors: array<vec4f, 32>,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var hider: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> shown_as: Look;
@group(0) @binding(4) var<storage, read> grains: array<Grain>;

const LAST_COLOR = 31.0;
const PICTURE = 6u;

// Стороны картинки: длинная — единица.
fn picture_sides() -> vec2f {
    let sides = shown_as.picture.zw * vec2f(textureDimensions(picture));
    return sides / max(max(sides.x, sides.y), 1e-6);
}

fn chance(number: u32, lane: u32) -> vec3f { return chance_of(number, lane, shown_as.count.z); }

fn color_at(share: f32) -> vec4f {
    let place = clamp(share, 0.0, 1.0) * LAST_COLOR;
    return mix(shown_as.colors[u32(floor(place))], shown_as.colors[u32(ceil(place))], fract(place));
}

struct Placed {
    @builtin(position) position: vec4f,
    // Место внутри частицы: на краю без мягкости — единица. Вдоль пути частица вытянута на `reach.x`.
    @location(0) own: vec2f,
    @location(1) @interpolate(flat) reach: vec2f,
    // Ширина мягкого края в долях радиуса и радиус в точках холста.
    @location(2) @interpolate(flat) soft: vec2f,
    // Уже умножен на прозрачность.
    @location(3) @interpolate(flat) color: vec4f,
    // Точка облака, а для ближних к зрителю — пустое третье число.
    @location(4) point: vec3f,
}

const NOWHERE = Placed(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), vec2f(0.0), vec2f(0.0), vec4f(0.0), vec3f(0.0));

@vertex
fn place_grain(@builtin(vertex_index) corner: u32, @builtin(instance_index) slot: u32) -> Placed {
    let born = shown_as.count.y;
    if slot >= born { return NOWHERE; }
    // Последняя родившаяся частица из тех, чьё место здесь.
    let crowd = shown_as.count.x;
    let last = born - 1u;
    let number = last - (last % crowd + crowd - slot) % crowd;
    let grain = grains[slot];
    let age = shown_as.canvas.w - grain.born;
    if grain.life <= 0.0 || age < 0.0 || age >= grain.life { return NOWHERE; }
    let share = age / grain.life;
    let random = chance(number, 3u);
    let more = chance(number, 4u);

    let place = grain.place + grain.speed * shown_as.clock.x;
    let camera = shown_as.clock.z;
    // Прошедшая сквозь глаз частица не видна.
    if place.z <= -camera * 0.95 { return NOWHERE; }
    let near = camera / (camera + place.z);
    let middle = place.xy * near;
    let own_size = shown_as.size.x * max(1.0 + (random.x * 2.0 - 1.0) * shown_as.size.y, 0.0);
    let radius = own_size * mix(1.0, shown_as.size.z, share) * near / 2.0;
    if radius <= 0.0 { return NOWHERE; }

    let is_landed = grain.landed.x > 0.0;
    // Севшая больше не вертится, а с краем предмета едет без следа за собой.
    let spun = select(age, grain.landed.x - grain.born, is_landed);
    let speed = select(grain.speed.xy * near, vec2f(0.0), is_landed);
    let pace = length(speed);
    // Вытянутость — это вид частицы, а выдержка размазывает её по-настоящему: на то же место приходится меньше света.
    // Картинку не вытягивают: её повернуло бы вдоль пути.
    let is_drawn = shown_as.count.w != PICTURE;
    let trail = select(0.0, pace * shown_as.size.w / 2.0, is_drawn);
    let smear = select(0.0, pace * shown_as.clock.y / 2.0, is_drawn);
    let spin = shown_as.life.z * (random.z * 2.0 - 1.0) * spun + random.y * TAU * step(0.001, abs(shown_as.life.z));
    let is_long = trail + smear > radius * 0.05;
    let angle = select(spin, atan2(speed.y, speed.x), is_long && pace > 0.0);
    var dark = 1.0;
    var width = 1.0;
    if shown_as.life.w > 0.0 {
        // Бумажка поворачивается к глазу то лицом, то ребром, и ребром она темнее.
        let turn = cos(spun * (4.0 + more.x * 6.0) + more.y * TAU);
        width = mix(1.0, abs(turn), shown_as.life.w);
        dark = mix(1.0, 0.65 + 0.35 * turn, shown_as.life.w);
    }

    let pixels = shown_as.canvas.z;
    let far = abs(place.z) / max(shown_as.clock.w, 1e-3);
    let blur = shown_as.edge.y * far * near;
    // Край шириной не меньше точки холста: иначе он был бы зубчатым.
    let soft = max(shown_as.edge.x * radius + blur, 1.0 / pixels);
    let reach = (trail + smear) / radius;
    let grown = radius + soft;
    let uv = vec2f(f32(corner & 1u), f32(corner >> 1u)) * 2.0 - 1.0;
    var half = vec2f(grown + trail + smear, grown);
    if !is_drawn { half = radius * picture_sides(); }
    let flat = uv * half * vec2f(1.0, width);
    let turned = vec2f(cos(angle) * flat.x - sin(angle) * flat.y, sin(angle) * flat.x + cos(angle) * flat.y);
    let at = (middle + turned) / shown_as.canvas.xy;

    let shown = smoothstep(0.0, 1.0, share / max(shown_as.life.x, 1e-4))
        * smoothstep(0.0, 1.0, (1.0 - share) / max(shown_as.life.y, 1e-4));
    // Размытая и размазанная частица занимает больше места, а света в ней столько же.
    let light = pow(radius / (radius + blur), 2.0) * (radius + trail) / (radius + trail + smear);
    let paint = color_at(select(share, more.z, shown_as.edge.w > 0.5));
    let alpha = paint.a * shown * light * shown_as.edge.z;
    if alpha <= 0.0 { return NOWHERE; }
    let color = vec4f(paint.rgb * dark * alpha, alpha);
    let is_far = !is_landed && place.z - shown_as.hidden.y >= shown_as.hidden.z;
    let is_behind = shown_as.hidden.x * f32(is_far);
    return Placed(vec4f(at.x, -at.y, 0.0, 1.0), uv * half / radius, vec2f(reach, 0.0), vec2f(soft / radius, radius * pixels), color, vec3f(middle + turned, is_behind));
}

const SOFT = 0u;
const DISC = 1u;
const SQUARE = 2u;
const FLAKE = 3u;
const RING = 4u;

// Расстояние до луча снежинки с двумя веточками. Лучей шесть, и все одинаковы: хватает одного.
fn flake(point: vec2f) -> f32 {
    let step_angle = TAU / 6.0;
    let angle = atan2(point.y, point.x);
    let folded = abs(angle - step_angle * round(angle / step_angle));
    let at = length(point) * vec2f(cos(folded), sin(folded));
    var near = length(at - vec2f(clamp(at.x, 0.0, 1.0), 0.0));
    for (var branch = 0; branch < 2; branch++) {
        let root = vec2f(0.42 + 0.28 * f32(branch), 0.0);
        let way = vec2f(0.5, 0.866) * (0.34 - 0.12 * f32(branch));
        let part = clamp(dot(at - root, way) / dot(way, way), 0.0, 1.0);
        near = min(near, length(at - root - way * part));
    }
    return near - 0.07;
}

// Насколько частица здесь видна из-за того, кто стоит перед ней.
fn seen_past(point: vec3f) -> f32 {
    if point.z < 0.5 { return 1.0; }
    let rows = shown_as.to_hider;
    let start = vec3f(point.xy, 1.0);
    let place = vec3f(dot(rows[0].xyz, start), dot(rows[1].xyz, start), dot(rows[2].xyz, start));
    let uv = place.xy / place.z;
    if place.z <= 0.0 || any(uv < vec2f(0.0)) || any(uv > vec2f(1.0)) { return 1.0; }
    return 1.0 - textureSampleLevel(hider, linear_sampler, uv, 0.0).a;
}

@fragment
fn paint_grain(input: Placed) -> @location(0) vec4f {
    if shown_as.count.w == PICTURE {
        let uv = shown_as.picture.xy + input.own / picture_sides() * shown_as.picture.zw;
        return textureSampleLevel(picture, linear_sampler, uv, 0.0) * input.color * seen_past(input.point);
    }
    // Вытянутая частица — это круг, который протащили вдоль пути.
    let along = max(abs(input.own.x) - input.reach.x, 0.0) * sign(input.own.x);
    let point = vec2f(along, input.own.y);
    let far = length(point);
    let soft = input.soft.x;
    var cover = 0.0;
    switch shown_as.count.w {
        case SOFT: {
            let share = clamp(1.0 - far / (1.0 + soft), 0.0, 1.0);
            cover = share * share * (3.0 - 2.0 * share);
        }
        case SQUARE: {
            let side = max(abs(point.x), abs(point.y)) * 1.13;
            cover = 1.0 - smoothstep(1.0 - soft, 1.0 + soft, side);
        }
        case FLAKE: {
            // Мелкую снежинку не разглядеть: лучи тоньше точки мерцали бы.
            let rays = 1.0 - smoothstep(-soft, soft, flake(point));
            let dot = 1.0 - smoothstep(1.0 - max(soft, 0.6), 1.0, far);
            cover = mix(dot * 0.8, rays, smoothstep(3.0, 9.0, input.soft.y));
        }
        case RING: {
            let ring = 1.0 - smoothstep(0.08, 0.08 + soft, abs(far - 0.9));
            let shine = 1.0 - smoothstep(0.1, 0.24 + soft, length(point - vec2f(-0.38, -0.42)));
            let film = (1.0 - smoothstep(0.9, 0.9 + soft, far)) * 0.12;
            cover = max(max(ring * 0.8, shine * 0.9), film);
        }
        case DISC: { cover = 1.0 - smoothstep(1.0 - soft, 1.0 + soft, far); }
        default: {
            // Искра: яркая середина и ореол.
            let core = 1.0 - smoothstep(0.15, 0.5 + soft, far);
            let glow = pow(clamp(1.0 - far / (1.0 + soft), 0.0, 1.0), 2.0) * 0.6;
            cover = max(core, glow);
        }
    }
    return input.color * cover * seen_past(input.point);
}
