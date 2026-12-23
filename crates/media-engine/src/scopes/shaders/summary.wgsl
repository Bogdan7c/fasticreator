// Складывает столбцы: из волны получается гистограмма, из отметок — итог по кадру.
// Так все точки кадра не толкаются у одного счётчика.
@group(0) @binding(0) var<storage, read_write> bins: array<u32>;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3u) {
    let level = id.x;
    let plane = id.y;
    var sum = 0u;
    for (var column = 0u; column < COLUMNS; column++) {
        sum += bins[wave_bin(plane, column, level)];
    }
    bins[HISTOGRAM + plane * LEVELS + level] = sum;
    if plane > 0u || level > 1u { return; }
    var marked = 0u;
    for (var column = 0u; column < COLUMNS; column++) {
        marked += bins[MARKS + level * COLUMNS + column];
    }
    bins[TOTALS + level] = marked;
}
