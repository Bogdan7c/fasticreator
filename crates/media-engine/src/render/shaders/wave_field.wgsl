// Достаёт с ленты высоту воды между двумя записями и то, где стоят берега.
@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> kind: WaveLook;
@group(0) @binding(2) var<storage, read> water_before: array<u32>;
@group(0) @binding(3) var<storage, read> water_after: array<u32>;

// Высота со знаком в пятнадцати битах и берег в старшем.
fn told(word: u32, half_: u32) -> vec2f {
    let own = word >> (16u * half_);
    let height = f32(extractBits(bitcast<i32>(own), 0u, 15u)) / 16383.0;
    return vec2f(height * HIGHEST, f32(own >> 15u & 1u));
}

@fragment
fn wave_field(input: Fragment) -> @location(0) vec4f {
    let at = vec2u(input.position.xy);
    let slot = at.y * (kind.grid.x / 2u) + at.x / 2u;
    let half_ = at.x & 1u;
    let was = told(water_before[kind.grid.z + slot], half_);
    let will = told(water_after[kind.grid.w + slot], half_);
    return vec4f(mix(was, will, kind.sizes.x), 0.0, 1.0);
}
