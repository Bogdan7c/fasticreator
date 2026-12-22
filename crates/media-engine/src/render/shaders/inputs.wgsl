// Входы проходов с постоянным набором параметров: укладка слоя, переход, вывод.
struct Params { slots: array<vec4f, 8> }
var<immediate> params: Params;
@group(0) @binding(0) var first_input: texture_2d<f32>;
@group(0) @binding(1) var second_input: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;
