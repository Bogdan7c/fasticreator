// Каждая часть каналов приводится к нулевому среднему и единичному разбросу по всей картинке, растягивается и
// прибавляется к тому, что было до блока.
var<workgroup> spreads: array<vec2f, PARTS>;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u, @builtin(local_invocation_index) local: u32) {
    if local < PARTS {
        var sum = vec2f();
        for (var run = 0u; run < RUNS; run++) { sum += sums[sums_start + run * PARTS + local]; }
        let mean = sum / COUNTED;
        spreads[local] = vec2f(mean.x, inverseSqrt(max(mean.y - mean.x * mean.x, 0.0) + EPSILON));
    }
    workgroupBarrier();
    let index = id.y * 65535u * 64u + id.x;
    if index >= COUNT { return; }
    let quad = index % CHANNELS;
    let spread = spreads[quad / (CHANNELS / PARTS)];
    let answer = (source[source_start + index] - spread.x) * spread.y * scale[quad] + shift[quad]
        + beside[beside_start + index];
    for (var lane = 0u; lane < 4u; lane++) { result[result_start + index * 4u + lane] = answer[lane]; }
}
