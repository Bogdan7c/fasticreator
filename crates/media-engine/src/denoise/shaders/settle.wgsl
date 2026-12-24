// Убирает одинокие сдвиги и переводит оставшиеся в точки полного кадра.
@group(0) @binding(0) var<storage, read> found: array<vec2f>;
@group(0) @binding(1) var<storage, read_write> shifts: array<vec2f>;

struct Place { grid: vec2u, start: u32, to: u32 }
var<immediate> place: Place;

fn median(values: array<f32, 9>) -> f32 {
    var v = values;
    for (var i = 0; i < 5; i++) {
        for (var j = i + 1; j < 9; j++) {
            let low = min(v[i], v[j]);
            v[j] = max(v[i], v[j]);
            v[i] = low;
        }
    }
    return v[4];
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id.xy >= place.grid) { return; }
    var xs: array<f32, 9>;
    var ys: array<f32, 9>;
    for (var i = 0; i < 9; i++) {
        let at = vec2u(clamp(vec2i(id.xy) + vec2i(i % 3, i / 3) - 1, vec2i(0), vec2i(place.grid) - 1));
        let shift = found[place.start + at.y * place.grid.x + at.x];
        xs[i] = shift.x;
        ys[i] = shift.y;
    }
    shifts[place.to + id.y * place.grid.x + id.x] = vec2f(median(xs), median(ys)) * 2.0;
}
