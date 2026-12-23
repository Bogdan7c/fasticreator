// Проявка обычного видео один к одному. Его числа — уже сигнал экрана, поэтому клип без правок
// обходится без перевода в свет и обратно; эффекту, которому нужен свет, его переведёт сборка.
struct Params {
    // Строки перевода YUV в RGB, w — сдвиг.
    red: vec4f,
    green: vec4f,
    blue: vec4f,
    // 1 — на входе уже RGBA, 0 — яркость и цветность отдельными картинками.
    rgba: f32,
    quarter_turns: f32,
    // Видимая доля поверхности.
    visible: vec2f,
    // Сдвиг выборки цветности.
    chroma_shift: vec2f,
}

fn area(first: texture_2d<f32>, second: texture_2d<f32>, at: Place, p: Params) -> Screen {
    let position = source_uv(at.uv, p.quarter_turns) * p.visible;
    if p.rgba > 0.5 {
        let color = look(first, position);
        return premultiplied(color.rgb, color.a);
    }
    let yuv = vec4f(look(first, position).r, look(second, position + p.chroma_shift).rg, 1.0);
    let color = vec3f(dot(p.red, yuv), dot(p.green, yuv), dot(p.blue, yuv));
    return vec4f(clamp(color, vec3f(0.0), vec3f(1.0)), 1.0);
}
