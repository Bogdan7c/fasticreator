//! Во что обходятся симуляции на этой видеокарте: частицы, зёрна, материал MPM, дым и ткань.
//!
//! Это замер перед выбором методов, а не движок: формулы настоящие, удобств нет. Запуск:
//! `cargo run --release -p gpu --example physics_costs [strict] [названия…]`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use gpu::*;
use std::time::Duration;

const WAIT: Duration = Duration::from_secs(20);

/// Свободные частицы: вихрь из трёх синусов, сопротивление, возврат в коробку.
const DUST: &str = "
struct Grain { place: vec4f, speed: vec4f, look: vec4f, life: vec4f }
@group(0) @binding(0) var<storage, read_write> grains: array<Grain>;
struct Step { count: u32, time: f32, step: f32, spare: f32 }
var<immediate> now: Step;
fn swirl(p: vec3f) -> vec3f {
    let a = sin(p.yzx * 3.1 + now.time) + sin(p.zxy * 6.3 - now.time * 0.7) * 0.5;
    let b = cos(p.zxy * 2.7 - now.time) + cos(p.yzx * 5.9 + now.time * 0.4) * 0.5;
    return a - b;
}
@compute @workgroup_size(256) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    var grain = grains[id.x];
    let wind = swirl(grain.place.xyz) * 0.4;
    grain.speed = vec4f(grain.speed.xyz + ((wind - grain.speed.xyz) * 1.5 + vec3f(0.0, -0.3, 0.0)) * now.step, 0.0);
    grain.place = vec4f(fract(grain.place.xyz + grain.speed.xyz * now.step), 1.0);
    grain.life.x += now.step;
    grains[id.x] = grain;
}";

/// Зёрна с ударами: в ячейке до восьми, соседей ищут в двадцати семи ячейках.
const GRAINS_HEAD: &str = "
const SLOTS = 8u;
struct Step { count: u32, side: u32, step: f32, spare: f32 }
var<immediate> now: Step;
fn cell_of(p: vec3f) -> vec3u { return vec3u(clamp(p, vec3f(0.0), vec3f(f32(now.side) - 1.0))); }
fn row(c: vec3u) -> u32 { return c.x + now.side * (c.y + now.side * c.z); }
";
const GRAINS_PUT: &str = "
@group(0) @binding(0) var<storage, read> places: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> counts: array<atomic<u32>>;
@group(0) @binding(2) var<storage, read_write> slots: array<u32>;
@compute @workgroup_size(256) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    let cell = row(cell_of(places[id.x].xyz));
    let slot = atomicAdd(&counts[cell], 1u);
    if slot < SLOTS { slots[cell * SLOTS + slot] = id.x; }
}";
const GRAINS_HIT: &str = "
@group(0) @binding(0) var<storage, read> places: array<vec4f>;
@group(0) @binding(1) var<storage, read> speeds: array<vec4f>;
@group(0) @binding(2) var<storage, read> counts: array<u32>;
@group(0) @binding(3) var<storage, read> slots: array<u32>;
@group(0) @binding(4) var<storage, read_write> next: array<vec4f>;
@compute @workgroup_size(128) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    let p = places[id.x].xyz; let v = speeds[id.x].xyz;
    let home = vec3i(cell_of(p));
    var push = vec3f(0.0, -9.8, 0.0);
    for (var z = -1; z <= 1; z++) { for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
        let at = home + vec3i(x, y, z);
        if any(at < vec3i(0)) || any(at >= vec3i(i32(now.side))) { continue; }
        let cell = row(vec3u(at));
        let held = min(counts[cell], SLOTS);
        for (var i = 0u; i < held; i++) {
            let other = slots[cell * SLOTS + i];
            if other == id.x { continue; }
            let away = p - places[other].xyz; let far = length(away);
            if far < 0.9 && far > 0.0001 {
                let n = away / far; let slide = speeds[other].xyz - v;
                push += n * (0.9 - far) * 900.0 + slide * 6.0;
            }
        }
    } } }
    next[id.x] = vec4f(v + push * now.step, 0.0);
}";
const GRAINS_MOVE: &str = "
@group(0) @binding(0) var<storage, read_write> places: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> speeds: array<vec4f>;
@group(0) @binding(2) var<storage, read> next: array<vec4f>;
@compute @workgroup_size(256) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    var v = next[id.x].xyz; var p = places[id.x].xyz + v * now.step;
    let wall = f32(now.side) - 0.5;
    v = select(v, -v * 0.2, (p < vec3f(0.5)) | (p > vec3f(wall)));
    p = clamp(p, vec3f(0.5), vec3f(wall));
    places[id.x] = vec4f(p, 1.0); speeds[id.x] = vec4f(v, 0.0);
}";

/// Материал MLS-MPM: частицы отдают импульс сетке целыми числами, сетка возвращает скорость.
const MPM_HEAD: &str = "
struct Bit { place: vec4f, speed: vec4f, a: vec4f, b: vec4f, c: vec4f, fa: vec4f, fb: vec4f, fc: vec4f }
struct Step { count: u32, side: u32, step: f32, elastic: u32 }
var<immediate> now: Step;
const SCALE = 1048576.0;
fn row(c: vec3u) -> u32 { return c.x + now.side * (c.y + now.side * c.z); }
fn shares(d: vec3f) -> array<vec3f, 3> {
    return array(0.5 * (0.5 - d) * (0.5 - d), 0.75 - d * d, 0.5 * (0.5 + d) * (0.5 + d));
}
";
const MPM_GIVE: &str = "
@group(0) @binding(0) var<storage, read> bits: array<Bit>;
@group(0) @binding(1) var<storage, read_write> cells: array<atomic<i32>>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    let bit = bits[id.x];
    let base = vec3u(bit.place.xyz); let d = bit.place.xyz - vec3f(base) - 0.5; let w = shares(d);
    let c = mat3x3f(bit.a.xyz, bit.b.xyz, bit.c.xyz);
    var stress = mat3x3f();
    if now.elastic == 1u {
        let f = mat3x3f(bit.fa.xyz, bit.fb.xyz, bit.fc.xyz);
        let j = max(determinant(f), 0.1);
        let push = 20.0 * log(j) - 10.0;
        let b = f * transpose(f);
        stress = 10.0 * b;
        stress[0][0] += push; stress[1][1] += push; stress[2][2] += push;
    } else {
        let press = max(3.0 * (pow(bit.place.w, -5.0) - 1.0), -0.05);
        stress = (c + transpose(c)) * 0.1;
        stress[0][0] -= press; stress[1][1] -= press; stress[2][2] -= press;
    }
    let affine = c - stress * (4.0 * now.step);
    for (var z = 0u; z < 3u; z++) { for (var y = 0u; y < 3u; y++) { for (var x = 0u; x < 3u; x++) {
        let share = w[x].x * w[y].y * w[z].z;
        let cell = base + vec3u(x, y, z) - 1u;
        let away = vec3f(cell) + 0.5 - bit.place.xyz;
        let gives = vec4i(vec4f(share * (bit.speed.xyz + affine * away), share) * SCALE);
        let at = row(cell) * 4u;
        atomicAdd(&cells[at], gives.x); atomicAdd(&cells[at + 1u], gives.y);
        atomicAdd(&cells[at + 2u], gives.z); atomicAdd(&cells[at + 3u], gives.w);
    } } }
}";
const MPM_GRID: &str = "
@group(0) @binding(0) var<storage, read> cells: array<vec4i>;
@group(0) @binding(1) var<storage, read_write> flow: array<vec4f>;
@compute @workgroup_size(4, 4, 4) fn main(@builtin(global_invocation_id) id: vec3u) {
    if any(id >= vec3u(now.side)) { return; }
    let at = row(id); let sum = vec4f(cells[at]) / SCALE;
    var v = vec3f(0.0);
    if sum.w > 0.0 {
        v = sum.xyz / sum.w; v.y -= 0.3 * now.step;
        let low = id < vec3u(3u); let high = id > vec3u(now.side - 4u);
        v = select(v, max(v, vec3f(0.0)), low); v = select(v, min(v, vec3f(0.0)), high);
    }
    flow[at] = vec4f(v, sum.w);
}";
const MPM_TAKE: &str = "
@group(0) @binding(0) var<storage, read_write> bits: array<Bit>;
@group(0) @binding(1) var<storage, read> flow: array<vec4f>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.count { return; }
    var bit = bits[id.x];
    let base = vec3u(bit.place.xyz); let d = bit.place.xyz - vec3f(base) - 0.5; let w = shares(d);
    var v = vec3f(0.0); var c = mat3x3f();
    for (var z = 0u; z < 3u; z++) { for (var y = 0u; y < 3u; y++) { for (var x = 0u; x < 3u; x++) {
        let share = w[x].x * w[y].y * w[z].z;
        let cell = base + vec3u(x, y, z) - 1u;
        let away = vec3f(cell) + 0.5 - bit.place.xyz;
        let part = flow[row(cell)].xyz * share;
        v += part;
        c += mat3x3f(part * away.x, part * away.y, part * away.z);
    } } }
    c *= 4.0;
    bit.speed = vec4f(v, 0.0);
    bit.a = vec4f(c[0], 0.0); bit.b = vec4f(c[1], 0.0); bit.c = vec4f(c[2], 0.0);
    let dt = now.step;
    if now.elastic == 1u {
        let f = mat3x3f(bit.fa.xyz, bit.fb.xyz, bit.fc.xyz);
        let g = f + (c * f) * dt;
        bit.fa = vec4f(g[0], 0.0); bit.fb = vec4f(g[1], 0.0); bit.fc = vec4f(g[2], 0.0);
    } else {
        bit.place.w = clamp(bit.place.w * (1.0 + dt * (c[0][0] + c[1][1] + c[2][2])), 0.6, 1.2);
    }
    let far = f32(now.side) - 2.0;
    bit.place = vec4f(clamp(bit.place.xyz + v * dt, vec3f(2.0), vec3f(far)), bit.place.w);
    bits[id.x] = bit;
}";

/// Дым на сетке `w`×`h`×`d`: перенос назад по скорости, расходимость, давление, поправка.
const SMOKE_HEAD: &str = "
struct Step { w: u32, h: u32, d: u32, step: f32 }
var<immediate> now: Step;
fn row(c: vec3i) -> u32 {
    let k = vec3u(clamp(c, vec3i(0), vec3i(vec3u(now.w, now.h, now.d)) - 1));
    return k.x + now.w * (k.y + now.h * k.z);
}
fn outside(id: vec3u) -> bool { return any(id >= vec3u(now.w, now.h, now.d)); }
";
const SMOKE_CARRY: &str = "
@group(0) @binding(0) var<storage, read> field: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> next: array<vec4f>;
fn at(p: vec3f) -> vec4f {
    let q = p - 0.5; let c = vec3i(floor(q)); let f = fract(q);
    let low = mix(mix(field[row(c)], field[row(c + vec3i(1,0,0))], f.x),
                  mix(field[row(c + vec3i(0,1,0))], field[row(c + vec3i(1,1,0))], f.x), f.y);
    if now.d == 1u { return low; }
    let high = mix(mix(field[row(c + vec3i(0,0,1))], field[row(c + vec3i(1,0,1))], f.x),
                   mix(field[row(c + vec3i(0,1,1))], field[row(c + vec3i(1,1,1))], f.x), f.y);
    return mix(low, high, f.z);
}
@compute @workgroup_size(WG) fn main(@builtin(global_invocation_id) id: vec3u) {
    if outside(id) { return; }
    let here = vec3f(id) + 0.5;
    var value = at(here - field[row(vec3i(id))].xyz * now.step);
    let size = vec3f(vec3u(now.w, now.h, now.d));
    let source = length((here / size - vec3f(0.5, 0.1, 0.5)) * vec3f(1.0, 1.0, select(1.0, 0.0, now.d == 1u)));
    if source < 0.06 { value = vec4f(value.x, 40.0, value.z, 1.0); }
    value.y += value.w * 20.0 * now.step;
    next[row(vec3i(id))] = value * vec4f(0.999, 0.999, 0.999, 0.998);
}";
const SMOKE_SPLIT: &str = "
@group(0) @binding(0) var<storage, read> field: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> spread: array<f32>;
@compute @workgroup_size(WG) fn main(@builtin(global_invocation_id) id: vec3u) {
    if outside(id) { return; }
    let c = vec3i(id);
    spread[row(c)] = 0.5 * (field[row(c + vec3i(1,0,0))].x - field[row(c - vec3i(1,0,0))].x
        + field[row(c + vec3i(0,1,0))].y - field[row(c - vec3i(0,1,0))].y
        + field[row(c + vec3i(0,0,1))].z - field[row(c - vec3i(0,0,1))].z);
}";
const SMOKE_PRESS: &str = "
@group(0) @binding(0) var<storage, read> spread: array<f32>;
@group(0) @binding(1) var<storage, read> press: array<f32>;
@group(0) @binding(2) var<storage, read_write> next: array<f32>;
@compute @workgroup_size(WG) fn main(@builtin(global_invocation_id) id: vec3u) {
    if outside(id) { return; }
    let c = vec3i(id);
    let flat_sum = press[row(c + vec3i(1,0,0))] + press[row(c - vec3i(1,0,0))]
        + press[row(c + vec3i(0,1,0))] + press[row(c - vec3i(0,1,0))];
    if now.d == 1u { next[row(c)] = (flat_sum - spread[row(c)]) * 0.25; return; }
    next[row(c)] = (flat_sum + press[row(c + vec3i(0,0,1))] + press[row(c - vec3i(0,0,1))] - spread[row(c)]) / 6.0;
}";
const SMOKE_FIX: &str = "
@group(0) @binding(0) var<storage, read> press: array<f32>;
@group(0) @binding(1) var<storage, read_write> field: array<vec4f>;
@compute @workgroup_size(WG) fn main(@builtin(global_invocation_id) id: vec3u) {
    if outside(id) { return; }
    let c = vec3i(id);
    let slope = vec3f(press[row(c + vec3i(1,0,0))] - press[row(c - vec3i(1,0,0))],
        press[row(c + vec3i(0,1,0))] - press[row(c - vec3i(0,1,0))],
        press[row(c + vec3i(0,0,1))] - press[row(c - vec3i(0,0,1))]);
    field[row(c)] -= vec4f(slope * 0.5, 0.0);
}";

/// Ткань XPBD: связи одного цвета не делят узлов, поэтому считаются разом.
const CLOTH_HEAD: &str = "
struct Step { side: u32, color: u32, step: f32, spare: f32 }
var<immediate> now: Step;
";
const CLOTH_FLY: &str = "
@group(0) @binding(0) var<storage, read_write> places: array<vec4f>;
@group(0) @binding(1) var<storage, read_write> before: array<vec4f>;
@compute @workgroup_size(256) fn main(@builtin(global_invocation_id) id: vec3u) {
    if id.x >= now.side * now.side { return; }
    let p = places[id.x]; let speed = (p.xyz - before[id.x].xyz) * 0.999;
    before[id.x] = p;
    if p.w > 0.0 { places[id.x] = vec4f(p.xyz + speed + vec3f(0.6, -9.8, 0.2) * now.step * now.step, p.w); }
}";
const CLOTH_TIE: &str = "
@group(0) @binding(0) var<storage, read_write> places: array<vec4f>;
const WAYS = array(vec2u(1,0), vec2u(0,1), vec2u(1,1), vec2u(1,1), vec2u(2,0), vec2u(0,2));
@compute @workgroup_size(16, 16) fn main(@builtin(global_invocation_id) id: vec3u) {
    var ways = WAYS; let kind = now.color / 2u; let way = ways[kind];
    // Чётные и нечётные связи вдоль своего направления.
    let along = select(id.x, id.y, way.x == 0u);
    let length_of = max(way.x, way.y);
    if (along / length_of) % 2u != now.color % 2u { return; }
    var a = id.xy; var b = id.xy + way;
    if kind == 3u { a = vec2u(id.x + 1u, id.y); b = vec2u(id.x, id.y + 1u); }
    if any(max(a, b) >= vec2u(now.side)) { return; }
    let i = a.x + a.y * now.side; let j = b.x + b.y * now.side;
    let p = places[i]; let q = places[j];
    let rest = length(vec2f(way)); let line = p.xyz - q.xyz; let far = max(length(line), 0.0001);
    let soft = select(0.0, 0.01, kind >= 2u);
    let fix = line * ((far - rest) / (far * (p.w + q.w + soft + 0.000001)));
    places[i] = vec4f(p.xyz - fix * p.w, p.w);
    places[j] = vec4f(q.xyz + fix * q.w, q.w);
}";

struct Bench {
    gpu: Gpu,
    frames: usize,
}

type Pass<'a> = (&'a ComputePipeline, Vec<&'a Buffer>, Vec<u8>, [u32; 3]);

fn words(numbers: &[u32], reals: &[f32]) -> Vec<u8> {
    let numbers = numbers.iter().flat_map(|it| it.to_le_bytes());
    numbers
        .chain(reals.iter().flat_map(|it| it.to_le_bytes()))
        .collect()
}

impl Bench {
    fn pipeline(&self, head: &str, body: &str, group: &str) -> ComputePipeline {
        let wgsl = format!("{head}{body}").replace("WG", group);
        let spec = ComputeSpec {
            label: "замер",
            wgsl: &wgsl,
            entry: "main",
        };
        self.gpu.create_compute_pipeline(&spec).unwrap()
    }

    fn storage(&self, bytes: u64) -> Buffer {
        self.gpu.create_storage(Purpose::Tensor, bytes).unwrap()
    }

    /// Буфер из четвёрок, которые даёт `value` по номеру.
    fn filled(&self, count: usize, value: impl Fn(usize) -> [f32; 4]) -> Buffer {
        let buffer = self.storage(count as u64 * 16);
        // Запись в буфер идёт кусками: одна запись не держит сотни мегабайт.
        const PIECE: usize = 1 << 18;
        for from in (0..count).step_by(PIECE) {
            let till = (from + PIECE).min(count);
            let bytes: Vec<u8> = (from..till)
                .flat_map(|i| value(i).map(f32::to_le_bytes))
                .flatten()
                .collect();
            let mut writing = self.gpu.computation().unwrap();
            let offset = from as u64 * 16;
            writing
                .write(
                    Slice {
                        buffer: &buffer,
                        offset,
                    },
                    &bytes,
                )
                .unwrap();
            let sent = writing.submit().unwrap();
            self.gpu.wait(sent, WAIT).unwrap();
        }
        buffer
    }

    /// Гоняет один и тот же кадр и печатает медиану и худшее время по часам видеокарты.
    fn run<'a>(
        &self,
        name: &str,
        steps: usize,
        clears: &[&Buffer],
        passes: impl Fn(usize) -> Vec<Pass<'a>>,
    ) {
        self.gpu.take_timings();
        let mut times = Vec::new();
        for frame in 0..self.frames {
            let mut work = self.gpu.computation().unwrap();
            let span = work.begin_span("кадр");
            for step in 0..steps {
                for buffer in clears {
                    work.clear(buffer);
                }
                for (pipeline, buffers, parameters, groups) in passes(frame * steps + step) {
                    work.dispatch(&Dispatch {
                        pipeline,
                        textures: &[],
                        buffers: &buffers,
                        parameters: &parameters,
                        groups,
                    })
                    .unwrap();
                }
            }
            work.end_span(span);
            let sent = work.submit().unwrap();
            self.gpu.wait(sent, WAIT).unwrap();
            for timing in self.gpu.take_timings() {
                times.extend(timing.spans.iter().map(|span| span.milliseconds));
            }
        }
        // Первые кадры разгоняют видеокарту.
        let mut calm = times.split_off(times.len() / 3);
        calm.sort_by(f64::total_cmp);
        let middle = calm[calm.len() / 2];
        let worst = calm[calm.len() * 95 / 100];
        println!(
            "{name:<44} {middle:>8.2} мс  p95 {worst:>7.2}  на шаг {:>7.3}",
            middle / steps as f64
        );
    }

    fn healthy(&self, name: &str, buffer: &Buffer) {
        let bytes = buffer.size().min(1 << 20);
        let mut reading = self.gpu.computation().unwrap();
        let seen = reading
            .download(Slice { buffer, offset: 0 }, bytes)
            .unwrap();
        let sent = reading.submit().unwrap();
        let seen = seen.read(&self.gpu, sent, WAIT).unwrap();
        let numbers = seen
            .as_chunks::<4>()
            .0
            .iter()
            .map(|it| f32::from_le_bytes(*it));
        assert!(
            numbers.clone().all(f32::is_finite),
            "{name}: расчёт развалился"
        );
        assert!(numbers.clone().any(|it| it != 0.0), "{name}: пусто");
    }

    fn dust(&self, count: usize) {
        let fly = self.pipeline("", DUST, "");
        let noise = |i: usize| ((i as f32 * 12.9898).sin() * 43758.547).fract().abs();
        let grains = self.filled(count * 4, |i| [noise(i), noise(i + 7), noise(i + 13), 0.0]);
        let name = format!("частицы в вихре, {count}");
        self.run(&name, 1, &[], |step| {
            let now = words(&[count as u32], &[step as f32 / 60.0, 1.0 / 60.0, 0.0]);
            vec![(
                &fly,
                vec![&grains],
                now,
                [(count as u32).div_ceil(256), 1, 1],
            )]
        });
        self.healthy(&name, &grains);
    }

    fn grains(&self, count: usize, side: u32) {
        let put = self.pipeline(GRAINS_HEAD, GRAINS_PUT, "");
        let hit = self.pipeline(GRAINS_HEAD, GRAINS_HIT, "");
        let go = self.pipeline(GRAINS_HEAD, GRAINS_MOVE, "");
        let cells = u64::from(side).pow(3);
        let across = side as usize - 2;
        let places = self.filled(count, |i| {
            [
                (i % across) as f32 + 1.0 + (i % 7) as f32 * 0.01,
                (i / across / across) as f32 + 1.0,
                (i / across % across) as f32 + 1.0,
                1.0,
            ]
        });
        let speeds = self.filled(count, |_| [0.0; 4]);
        let next = self.storage(count as u64 * 16);
        let (counts, slots) = (self.storage(cells * 4), self.storage(cells * 32));
        let name = format!("зёрна с ударами 3D, {count}, 4 шага");
        self.run(&name, 4, &[&counts], |_| {
            let now = words(&[count as u32, side], &[1.0 / 240.0, 0.0]);
            let groups = |size: u32| [(count as u32).div_ceil(size), 1, 1];
            vec![
                (
                    &put,
                    vec![&places, &counts, &slots],
                    now.clone(),
                    groups(256),
                ),
                (
                    &hit,
                    vec![&places, &speeds, &counts, &slots, &next],
                    now.clone(),
                    groups(128),
                ),
                (&go, vec![&places, &speeds, &next], now, groups(256)),
            ]
        });
        self.healthy(&name, &places);
    }

    fn material(&self, count: usize, side: u32, elastic: bool) {
        let give = self.pipeline(MPM_HEAD, MPM_GIVE, "");
        let grid = self.pipeline(MPM_HEAD, MPM_GRID, "");
        let take = self.pipeline(MPM_HEAD, MPM_TAKE, "");
        let cells = u64::from(side).pow(3);
        // По восемь частиц на ячейку, слоями от пола.
        let across = (side as usize - 8) * 2;
        let bits = self.filled(count * 8, |i| {
            let (bit, part) = (i / 8, i % 8);
            match part {
                0 => [
                    (bit % across) as f32 * 0.5 + 4.0,
                    (bit / across / across) as f32 * 0.5 + 4.0,
                    (bit / across % across) as f32 * 0.5 + 4.0,
                    1.0,
                ],
                5 => [1.0, 0.0, 0.0, 0.0],
                6 => [0.0, 1.0, 0.0, 0.0],
                7 => [0.0, 0.0, 1.0, 0.0],
                _ => [0.0; 4],
            }
        });
        let (sums, flow) = (self.storage(cells * 16), self.storage(cells * 16));
        let kind = if elastic {
            "упругий"
        } else {
            "жидкость"
        };
        let name = format!("материал MPM {kind}, {count}, {side}³, 4 шага");
        self.run(&name, 4, &[&sums], |_| {
            let now = [
                words(&[count as u32, side], &[0.1]),
                words(&[u32::from(elastic)], &[]),
            ]
            .concat();
            let bits_groups = [(count as u32).div_ceil(64), 1, 1];
            vec![
                (&give, vec![&bits, &sums], now.clone(), bits_groups),
                (
                    &grid,
                    vec![&sums, &flow],
                    now.clone(),
                    [side.div_ceil(4); 3],
                ),
                (&take, vec![&bits, &flow], now, bits_groups),
            ]
        });
        self.healthy(&name, &bits);
    }

    fn smoke(&self, size: [u32; 3], rounds: usize) {
        let flat = size[2] == 1;
        let group = if flat { "8, 8, 1" } else { "4, 4, 4" };
        let made = |body| self.pipeline(SMOKE_HEAD, body, group);
        let (carry, split, press, fix) = (
            made(SMOKE_CARRY),
            made(SMOKE_SPLIT),
            made(SMOKE_PRESS),
            made(SMOKE_FIX),
        );
        let cells = size.iter().map(|it| u64::from(*it)).product::<u64>();
        let fields = [
            self.filled(cells as usize, |_| [0.0; 4]),
            self.storage(cells * 16),
        ];
        let spread = self.storage(cells * 4);
        let presses = [self.storage(cells * 4), self.storage(cells * 4)];
        let mut clean = self.gpu.computation().unwrap();
        for buffer in &presses {
            clean.clear(buffer);
        }
        clean.submit().unwrap();
        let groups = if flat {
            [size[0].div_ceil(8), size[1].div_ceil(8), 1]
        } else {
            size.map(|it| it.div_ceil(4))
        };
        let name = format!(
            "дым {}×{}×{}, давление {rounds} раз",
            size[0], size[1], size[2]
        );
        self.run(&name, 1, &[], |step| {
            let now = words(&size, &[1.0 / 60.0]);
            let (old, new) = (&fields[step % 2], &fields[(step + 1) % 2]);
            let mut passes: Vec<Pass<'_>> = vec![
                (&carry, vec![old, new], now.clone(), groups),
                (&split, vec![new, &spread], now.clone(), groups),
            ];
            for round in 0..rounds {
                let (from, to) = (&presses[round % 2], &presses[(round + 1) % 2]);
                passes.push((&press, vec![&spread, from, to], now.clone(), groups));
            }
            passes.push((&fix, vec![&presses[rounds % 2], new], now, groups));
            passes
        });
        self.healthy(&name, &fields[0]);
        // Глазами видно то, чего не видят числа: похож ли расчёт на дым.
        if let (true, Some(folder)) = (flat, std::env::var_os("PHYSICS_PICTURES")) {
            let mut reading = self.gpu.computation().unwrap();
            let seen = reading
                .download(
                    Slice {
                        buffer: &fields[0],
                        offset: 0,
                    },
                    cells * 16,
                )
                .unwrap();
            let sent = reading.submit().unwrap();
            let seen = seen.read(&self.gpu, sent, WAIT).unwrap();
            let mut picture = format!("P5\n{} {}\n255\n", size[0], size[1]).into_bytes();
            for row in (0..size[1] as usize).rev() {
                let line = &seen[row * size[0] as usize * 16..][..size[0] as usize * 16];
                picture.extend(line.as_chunks::<16>().0.iter().map(|cell| {
                    let density = f32::from_le_bytes([cell[12], cell[13], cell[14], cell[15]]);
                    (density.clamp(0.0, 1.0) * 255.0) as u8
                }));
            }
            std::fs::write(
                std::path::Path::new(&folder).join(format!("smoke-{}.pgm", size[0])),
                picture,
            )
            .unwrap();
        }
    }

    fn cloth(&self, side: u32, steps: usize) {
        let fly = self.pipeline(CLOTH_HEAD, CLOTH_FLY, "");
        let tie = self.pipeline(CLOTH_HEAD, CLOTH_TIE, "");
        let place = |i: usize| {
            let (x, y) = (i as u32 % side, i as u32 / side);
            let held = y == 0 && (x == 0 || x == side - 1);
            [x as f32, 0.0, y as f32, if held { 0.0 } else { 1.0 }]
        };
        let count = (side * side) as usize;
        let (places, before) = (self.filled(count, place), self.filled(count, place));
        let name = format!("ткань XPBD {side}×{side}, {steps} подшагов");
        self.run(&name, steps, &[], |_| {
            let now = |color: u32| words(&[side, color], &[1.0 / 60.0 / steps as f32, 0.0]);
            let mut passes: Vec<Pass<'_>> = vec![(
                &fly,
                vec![&places, &before],
                now(0),
                [(side * side).div_ceil(256), 1, 1],
            )];
            passes.extend((0..12).map(|color| {
                (
                    &tie,
                    vec![&places],
                    now(color),
                    [side.div_ceil(16), side.div_ceil(16), 1],
                )
            }));
            passes
        });
        self.healthy(&name, &places);
    }
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let strict = words.iter().any(|word| word == "strict");
    let wanted = |name: &str| {
        words.iter().all(|word| word == "strict") || words.iter().any(|word| word == name)
    };
    let validation = if strict {
        Validation::Strict
    } else {
        Validation::Off
    };
    let frames = std::env::var("PHYSICS_FRAMES")
        .ok()
        .and_then(|it| it.parse().ok());
    let bench = Bench {
        gpu: Gpu::headless(validation).unwrap(),
        frames: frames.unwrap_or(if strict { 3 } else { 60 }),
    };
    bench.gpu.set_profiling(true);
    // Под строгой проверкой важна правильность, а не размер.
    let full = !strict;
    if wanted("dust") {
        for count in [10_000, 100_000, 1_000_000]
            .into_iter()
            .filter(|it| full || *it < 50_000)
        {
            bench.dust(count);
        }
    }
    if wanted("grains") {
        for (count, side) in [(10_000, 32), (100_000, 64), (300_000, 96)]
            .into_iter()
            .filter(|it| full || it.0 < 50_000)
        {
            bench.grains(count, side);
        }
    }
    if wanted("material") {
        for elastic in [false, true] {
            for (count, side) in [(10_000, 32), (100_000, 64), (300_000, 96)]
                .into_iter()
                .filter(|it| full || it.0 < 50_000)
            {
                bench.material(count, side, elastic);
            }
        }
    }
    if wanted("smoke") {
        let sizes = [
            [256, 256, 1],
            [960, 540, 1],
            [1920, 1080, 1],
            [64, 64, 64],
            [128, 128, 128],
            [192, 192, 192],
        ];
        for size in sizes
            .into_iter()
            .filter(|it| full || it[0] * it[1] * it[2] < 300_000)
        {
            bench.smoke(size, 40);
        }
    }
    if wanted("cloth") {
        for side in [32, 64, 128, 256]
            .into_iter()
            .filter(|it| full || *it < 100)
        {
            bench.cloth(side, 10);
        }
    }
    bench.gpu.wait_idle(WAIT).unwrap();
    let complaints = bench.gpu.complaints();
    assert!(complaints.is_empty(), "{complaints:?}");
}
