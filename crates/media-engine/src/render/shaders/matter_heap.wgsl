// Поле вещества: каждая крупинка — мягкое пятно, пятна складываются. Край потом проводит `matter_face.wgsl`.
@group(0) @binding(0) var linear_sampler: sampler;
@group(0) @binding(1) var<storage, read> kind: Look;
@group(0) @binding(2) var<storage, read> grains_before: array<u32>;
@group(0) @binding(3) var<storage, read> grains_after: array<u32>;

// Крупинок в клетке в покое: по ним пятно делают такой силы, чтобы внутри вещества поле было единицей.
const FULL = 4.0;
// С такой скоростью, в клетках за секунду, вода уже белеет.
const FOAMS = 60.0;
// Радиус пятна одинокой капли, в клетках.
const DROP = 0.55;

struct Spot {
    @builtin(position) position: vec4f,
    @location(0) own: vec2f,
    @location(1) @interpolate(flat) foam: f32,
}

@vertex
fn place_spot(@builtin(vertex_index) vertex: u32) -> Spot {
    let number = vertex / 6u;
    let nothing = Spot(vec4f(2.0, 2.0, 2.0, 1.0), vec2f(0.0), 0.0);
    if number >= kind.grains.z { return nothing; }
    let shown = shown_between(grains_before[kind.grains.x + number], grains_after[kind.grains.y + number], kind);
    if !shown.is_there { return nothing; }
    let corner = quad_corner(vertex % 6u) * 2.0 - 1.0;
    let at = (shown.place + corner * kind.sizes.y) / kind.canvas.xy;
    let foam = clamp(length(shown.speed) / (kind.light.w * FOAMS) - 0.5, 0.0, 1.0);
    return Spot(vec4f(at.x, -at.y, 0.0, 1.0), corner, foam);
}

@fragment
fn heap_spot(input: Spot) -> @location(0) vec4f {
    let far = dot(input.own, input.own);
    if far >= 1.0 { return vec4f(0.0); }
    let cells = kind.sizes.y / kind.light.w;
    // Площадь под горкой `(1 - r²)²` — треть круга.
    let whole = 3.14159265 / 3.0 * cells * cells * FULL;
    let share = (1.0 - far) * (1.0 - far) / whole;
    // Одинокая капля в общем поле до порога не дотягивает: у неё есть своё пятно, узкое, но полной силы.
    let near = max(1.0 - far * cells * cells / (DROP * DROP), 0.0);
    return vec4f(share, share * input.foam, near * near, share);
}
