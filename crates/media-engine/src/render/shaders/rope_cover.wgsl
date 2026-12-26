// Куски верёвки, которые посчитал `rope_lay.wgsl`. Доля точки берётся по расстоянию до куска, и из налегающих остаётся
// самая большая: где верёвка легла сама на себя, она не становится плотнее.
struct Look {
    // Размер картинки и её середина в точках фигуры.
    size: vec4f,
    // Пикселей картинки в пикселе проекта; во сколько раз клип растянут по осям.
    scale: vec4f,
}

struct Piece {
    ends: vec4f,
    width: vec4f,
    course: vec4f,
}

@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> rope: Look;
@group(0) @binding(2) var<storage, read> pieces: array<Piece>;

const FLAT = 1.0;
const SQUARE = 2.0;

struct PieceFragment {
    @builtin(position) position: vec4f,
    @location(0) place: vec2f,
    @location(1) @interpolate(flat) index: u32,
}

// Точек картинки в единице длины линии: клип потом растянут, и по осям она бывает разной.
fn density() -> f32 { return rope.scale.x / sqrt(max(rope.scale.y * rope.scale.z, 1e-9)); }

@vertex
fn place_piece(@builtin(vertex_index) vertex: u32) -> PieceFragment {
    let piece = pieces[vertex / 6u];
    if piece.course.w < 0.5 { return PieceFragment(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), 0u); }
    let way = piece.ends.zw - piece.ends.xy;
    let whole = length(way);
    let toward = select(vec2f(1.0, 0.0), way / max(whole, 1e-9), whole > 0.0);
    let aside = vec2f(-toward.y, toward.x);
    // Точка сглаживания и угол квадратного конца.
    let reach = max(piece.width.x, piece.width.y) * 1.5 + 1.5 / density();
    let corner = quad_corner(vertex % 6u);
    let place = piece.ends.xy + toward * mix(-reach, whole + reach, corner.x) + aside * (corner.y * 2.0 - 1.0) * reach;
    let at = (rope.size.zw + place / rope.scale.yz * rope.scale.x) / rope.size.xy;
    return PieceFragment(vec4f(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.0, 1.0), place, vertex / 6u);
}

// Вдоль куска и поперёк него.
fn laid_on(piece: Piece, place: vec2f) -> vec3f {
    let way = piece.ends.zw - piece.ends.xy;
    let whole = length(way);
    let toward = select(vec2f(1.0, 0.0), way / max(whole, 1e-9), whole > 0.0);
    let own = place - piece.ends.xy;
    return vec3f(dot(own, toward), abs(dot(own, vec2f(-toward.y, toward.x))), whole);
}

@fragment
fn cover_piece(input: PieceFragment) -> @location(0) vec4f {
    let piece = pieces[input.index];
    let on = laid_on(piece, input.place);
    let along = on.x;
    let half = mix(piece.width.x, piece.width.y, clamp(along / max(on.z, 1e-9), 0.0, 1.0));
    let scale = density();
    var cover = clamp((half - on.y) * scale + 0.5, 0.0, 1.0);
    let past = vec2f(-along, along - on.z);
    for (var end = 0u; end < 2u; end++) {
        let cap = piece.width[2u + end];
        if cap == FLAT {
            cover = min(cover, clamp(-past[end] * scale + 0.5, 0.0, 1.0));
        } else if cap == SQUARE {
            cover = min(cover, clamp((half - past[end]) * scale + 0.5, 0.0, 1.0));
        } else if past[end] > 0.0 {
            cover = min(cover, clamp((half - length(vec2f(past[end], on.y))) * scale + 0.5, 0.0, 1.0));
        }
    }
    return vec4f(0.0, cover, 0.0, 0.0);
}

@fragment
fn course_piece(input: PieceFragment) -> @location(0) vec4f {
    let piece = pieces[input.index];
    let on = laid_on(piece, input.place);
    if on.y > max(piece.width.x, piece.width.y) + 1.0 / density() { discard; }
    let share = mix(piece.course.x, piece.course.y, clamp(on.x / max(on.z, 1e-9), 0.0, 1.0));
    return vec4f(share, 0.0, 0.0, 1.0);
}
