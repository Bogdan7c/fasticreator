// Кладёт ряды в память половинной точностью: каждый на своё место.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= STEPS * (WIDTH / 8u) { return; }
    let row = id.x / (WIDTH / 8u);
    let inside = id.x % (WIDTH / 8u);
    let at = source_start + id.x * 2u;
    let near = source[at];
    let far = source[at + 1u];
    memory[kept_row(row) * (WIDTH / 8u) + inside] =
        vec4u(pack2x16float(near.xy), pack2x16float(near.zw),
              pack2x16float(far.xy), pack2x16float(far.zw));
}
