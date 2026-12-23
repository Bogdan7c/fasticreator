// Маска по цвету: какие точки картинки принадлежат диапазону, и мягкий край у того, что вышло.

struct Params {
    range: ColorRange,
    // Как цвет картинки показывают на экране: поля `Tone` и вид цвета (0 свет, 1 правка, 2 экран).
    tone: vec4f,
    // Радиус размытия вдоль одной стороны, в долях картинки.
    reach: vec4f,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
// Место второй картинки: у проходов масок их всегда две.
@group(0) @binding(1) var unused: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
@group(0) @binding(3) var<storage, read> params: Params;

const LIGHT = 0.0;
const GRADE = 1.0;
const STEPS = 12;

@fragment
fn color_range(input: Fragment) -> @location(0) vec4f {
    var color = look(picture, input.uv);
    let tone = Tone(params.tone.x, params.tone.y, params.tone.z);
    if params.tone.w == LIGHT {
        color = light_to_screen(color, tone);
    } else if params.tone.w == GRADE {
        color = grade_to_screen(color, tone);
    }
    return vec4f(share_in_range(straight(color), params.range), 0.0, 0.0, 1.0);
}

// Размывает вдоль одной стороны; вторым проходом — вдоль другой.
@fragment
fn soften(input: Fragment) -> @location(0) vec4f {
    var sum = 0.0;
    var whole = 0.0;
    for (var index = -STEPS; index <= STEPS; index++) {
        let away = f32(index) / f32(STEPS);
        let weight = exp(-4.5 * away * away);
        sum += weight * look(picture, input.uv + params.reach.xy * away).r;
        whole += weight;
    }
    return vec4f(sum / whole, 0.0, 0.0, 1.0);
}
