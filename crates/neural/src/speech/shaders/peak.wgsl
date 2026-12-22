// Самое громкое место всего куска.
var<workgroup> parts: array<f32, 64>;

@compute @workgroup_size(64)
fn main(@builtin(local_invocation_index) local: u32) {
    var top = -10.0;
    for (var i = local; i < STEPS * 2u * BANDS; i += 64u) {
        top = max(top, levels[levels_start + i]);
    }
    parts[local] = top;
    workgroupBarrier();
    if local == 0u {
        for (var i = 1u; i < 64u; i++) { top = max(top, parts[i]); }
        result[result_start] = top;
    }
}
