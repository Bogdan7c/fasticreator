// Цвета на двойном листе расходятся туда, где их не было: сначала лист уменьшают, потом увеличивают обратно, и пустое
// место занимает ближайший известный цвет.
struct Params {
    // Ноль — уменьшить, один — увеличить.
    is_rising: f32,
}

// Лист этого размера и, на обратном пути, уже заполненный вдвое меньший.
@group(0) @binding(0) var sheet: texture_2d<f32>;
@group(0) @binding(1) var smaller: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

// Столько веса хватает, чтобы дальних соседей уже не спрашивать.
const ENOUGH = 0.5;

@fragment
fn clean_fill(input: Fragment) -> @location(0) vec4f {
    let side = select(0.0, 1.0, input.uv.x >= 0.5);
    let uv = vec2f(fract(input.uv.x * 2.0), input.uv.y);
    let size = vec2f(textureDimensions(sheet));
    if params.is_rising == 0.0 {
        let point = 1.0 / vec2f(size.x * 0.5, size.y);
        var sum = vec4f(0.0);
        for (var y = 0; y < 2; y++) {
            for (var x = 0; x < 2; x++) {
                let at = uv + (vec2f(vec2i(x, y)) - 0.5) * point;
                sum += look(sheet, sheet_uv(at, side, size)) / 4.0;
            }
        }
        return sum;
    }
    let own = look(sheet, sheet_uv(uv, side, size));
    let far = look(smaller, sheet_uv(uv, side, vec2f(textureDimensions(smaller))));
    let rest = max(1.0 - own.a / ENOUGH, 0.0);
    // Дальний цвет входит с тем весом, которого не хватило ближнему. Сам по себе вес роли не играет: важно
    // отношение, поэтому дальний сначала приводится к единице.
    let sum = own + far / max(far.a, 1e-9) * rest * ENOUGH;
    return sum;
}
