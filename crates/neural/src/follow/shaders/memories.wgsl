// Раскладывает память для внимания: воспоминания как есть и они же с местом и возрастом.
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= COUNT { return; }
    let place = id.x / LANES;
    let lane = id.x % LANES;
    var known: vec4f;
    var marks = vec4f();
    if place < FRAMES * KEPT {
        known = memories[memories_start + id.x];
        // У пустого куска возраста нет, но его никто и не увидит.
        let age = u32(max(ages[ages_start + place / KEPT], 0.0));
        marks = places[place % KEPT * LANES + lane] + by_age[age * LANES + lane];
    } else {
        known = pointers[pointers_start + id.x - FRAMES * KEPT * LANES];
    }
    for (var i = 0u; i < 4u; i++) {
        plain[plain_start + id.x * 4u + i] = known[i];
        placed[placed_start + id.x * 4u + i] = known[i] + marks[i];
    }
}
