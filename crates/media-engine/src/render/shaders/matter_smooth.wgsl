// Поле вещества, размытое чуть больше чем на полклетки: по нему проводят край и кладут свет. Крупинки лежат неровно, и на самом поле
// поверхность рябила бы.
@group(0) @binding(0) var heap: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;
@group(0) @binding(2) var<storage, read> kind: Look;

const REACH = 8;

@fragment
fn smooth_heap(input: Fragment) -> @location(0) vec4f {
    // Четвёртое число холста — вдоль чего размывают: ноль — вдоль строк, единица — вдоль столбцов.
    let way = select(vec2i(1, 0), vec2i(0, 1), kind.canvas.w > 0.5);
    let last = vec2i(textureDimensions(heap)) - 1;
    let here = vec2i(input.position.xy);
    let wide = max(SMOOTH * kind.light.w * kind.canvas.z, 0.3);
    var sum = vec4f(0.0);
    var whole = 0.0;
    for (var step = -REACH; step <= REACH; step++) {
        let share = exp(-0.5 * f32(step * step) / (wide * wide));
        sum += textureLoad(heap, clamp(here + way * step, vec2i(0), last), 0) * share;
        whole += share;
    }
    return sum / whole;
}
