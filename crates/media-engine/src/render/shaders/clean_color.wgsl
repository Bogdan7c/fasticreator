// Цвет предмета без цвета старого фона. На полупрозрачной точке видна смесь, доли в ней известны из маски, а чистые
// цвета берутся рядом: у ближайших мест, которые точно предмет и точно фон.
struct Params {
    is_light: f32,
    strength: f32,
    // Один — остаётся не предмет, а то, что вокруг него.
    keeps_ground: f32,
    // Один — цвет нужен и за краем маски: край отодвигают или размывают.
    goes_outside: f32,
}

@group(0) @binding(0) var picture: texture_2d<f32>;
@group(0) @binding(1) var object: texture_2d<f32>;
@group(0) @binding(2) var sheet: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<storage, read> params: Params;

// Меньше этой доли предмета всё равно не видно, и трогать картинку незачем.
const FAINT = 0.02;

fn known(uv: vec2f, side: f32) -> vec4f {
    let color = look(sheet, sheet_uv(uv, side, vec2f(textureDimensions(sheet))));
    return vec4f(color.rgb / max(color.a, 1e-9), color.a);
}

@fragment
fn clean_color(input: Fragment) -> @location(0) vec4f {
    let seen = look(picture, input.uv);
    let object_share = look(object, input.uv).r;
    let share = mix(object_share, 1.0 - object_share, params.keeps_ground);
    if share >= 1.0 { return seen; }
    let kept = known(input.uv, params.keeps_ground);
    let removed = known(input.uv, 1.0 - params.keeps_ground);
    // Точно известного предмета или фона в кадре нет: спросить не у кого.
    if kept.a <= 0.0 || removed.a <= 0.0 { return seen; }
    let color = eye_scale(seen.rgb, params.is_light);
    // Чем плотнее предмет, тем больше веры самой точке, а не соседям.
    let own = kept.rgb + share * (color - share * kept.rgb - (1.0 - share) * removed.rgb);
    let clean = from_eye_scale(max(own, vec3f(0.0)), params.is_light);
    let reach = max(smoothstep(0.0, FAINT, share), params.goes_outside);
    return vec4f(mix(seen.rgb, clean, params.strength * reach), seen.a);
}
