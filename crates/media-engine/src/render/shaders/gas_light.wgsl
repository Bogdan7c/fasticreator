// Свет в дыму: сколько его дошло сверху сквозь остальной дым и сколько добавляет пламя вокруг.
@group(0) @binding(0) var field: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> kind: GasLook;

const LOOKS = 10;
const AROUND = 16;

fn here(uv: vec2f) -> vec2f { return textureSampleLevel(field, linear_sampler, uv, 0.0).xy; }

@fragment
fn gas_light(input: Fragment) -> @location(0) vec4f {
    let own = here(input.uv);
    if own.x + own.y <= 0.0 { return vec4f(0.0); }
    let ratio = vec2f(kind.air.w / kind.air.z, 1.0);
    // Путь к свету — доли высоты кадра. Дальше шаги шире: ближний дым затеняет чётче.
    var veil = 0.0;
    var far = 0.004;
    for (var look_ = 0; look_ < LOOKS; look_++) {
        let next = far * 1.45;
        veil += here(input.uv + TO_LIGHT * ratio * far).x * (next - far);
        far = next;
    }
    let lit = exp(-veil * kind.sizes.z * 9.0);
    var glow = 0.0;
    if kind.sizes.y > 0.5 {
        for (var tap = 0; tap < AROUND; tap++) {
            let turn = f32(tap) * 2.399963;
            let away = sqrt((f32(tap) + 0.5) / f32(AROUND)) * 0.12;
            glow += here(input.uv + vec2f(cos(turn), sin(turn)) * away * ratio).y;
        }
        glow /= f32(AROUND);
    }
    return vec4f(own, lit, glow);
}
