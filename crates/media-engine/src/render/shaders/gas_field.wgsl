// Достаёт дым с ленты: копоть и жар каждой клетки между двумя записями.
@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> kind: GasLook;
@group(0) @binding(2) var<storage, read> gas_before: array<u32>;
@group(0) @binding(3) var<storage, read> gas_after: array<u32>;

// В числе две соседние клетки, в каждой половине — корень из густоты, а у пламени корни из густоты и жара.
fn told(word: u32, half_: u32) -> vec2f {
    let own = word >> (16u * half_) & 0xffffu;
    if kind.sizes.y > 0.5 {
        let roots = vec2f(f32(own & 0xffu), f32(own >> 8u)) / 255.0;
        return roots * roots * vec2f(THICKEST, 1.0);
    }
    let root = f32(own) / 65535.0;
    return vec2f(root * root * THICKEST, 0.0);
}

@fragment
fn gas_field(input: Fragment) -> @location(0) vec4f {
    let at = vec2u(input.position.xy);
    let slot = at.y * (kind.grid.x / 2u) + at.x / 2u;
    let half_ = at.x & 1u;
    let own = mix(told(gas_before[kind.grid.z + slot], half_), told(gas_after[kind.grid.w + slot], half_), kind.sizes.x);
    return vec4f(own, 0.0, 0.0);
}
