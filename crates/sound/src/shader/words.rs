//! Слова, которые видит шейдер узла, и функции за ними.
//!
//! Автор пишет обычный WGSL без единой привязки: ни номеров буферов, ни чужой памяти он не видит. Имена в его
//! тексте получают приставку узла, поэтому несколько узлов уживаются в одном шейдере.
use super::table::{self, NodeTable};
use crate::{
    node::{InputPort, Memory, MemoryShape, Node, Over},
    wave,
};
use property::{Id, Knob};
use std::fmt::Write as _;

/// Слова, одинаковые у всех узлов.
pub(crate) const COMMON: &[&str] = &[
    // Длина блока, число каналов и частота.
    "frames",
    "channels",
    "rate",
    // Своё число узла и номер отсчёта проекта.
    "seed",
    "moment",
    "sine",
    "noise",
    // Удары, которые звучат в этом блоке.
    "hits",
    "hit_age",
    "hit_strength",
    "hit_seed",
    // Записать отсчёт: только для `over = "channels"`.
    "put",
    // Главная функция: её пишет автор.
    "sound",
    "run",
];

/// Слова, которые автор обязан написать сам.
pub(crate) const MAIN: [&str; 2] = ["sound", "run"];

/// Имя из описания так, как оно выглядит в WGSL.
pub(crate) fn field(id: Id) -> String {
    id.as_str().replace('-', "_")
}

/// Слова этого узла: ручки, входы и память.
pub(crate) fn of(
    inputs: &[InputPort],
    knobs: &[Knob],
    accumulated: &[Id],
    memories: &[Memory],
) -> Vec<String> {
    let mut words: Vec<String> = knobs.iter().map(Knob::field).collect();
    words.extend(accumulated.iter().map(|id| format!("{}_phase", field(*id))));
    for port in inputs {
        let name = field(port.id);
        words.push(format!("{name}_at"));
        words.push(name);
    }
    for memory in memories {
        let name = field(memory.id);
        words.push(format!("set_{name}"));
        words.push(name);
    }
    words
}

pub(crate) fn of_node(node: &Node) -> Vec<String> {
    let accumulated = node.knobs().iter().map(Knob::id);
    let accumulated: Vec<Id> = accumulated.filter(|id| node.accumulates(*id)).collect();
    of(node.inputs(), node.knobs(), &accumulated, node.memories())
}

/// Откуда узел берёт вход.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// Вход не соединён.
    Silence,
    /// Буфер с этим именем.
    Ring(String),
    /// Сосед из того же прохода: его приставка.
    Neighbour(String),
}

/// Общая часть любого прохода.
pub(super) fn common() -> String {
    let [frames, channels, rate, turns] =
        [table::FRAMES, table::CHANNELS, table::RATE, table::TURNS];
    let [place, length, frame_step, channel_step, broken] = [
        table::OUT_PLACE,
        table::OUT_LENGTH,
        table::OUT_FRAME_STEP,
        table::OUT_CHANNEL_STEP,
        table::BROKEN,
    ];
    let segment = table::SEGMENT_WORDS;
    format!(
        "var<private> host_frames: u32;
var<private> host_channels: u32;
var<private> host_rate: f32;
var<private> host_turns: i32;
fn host_begin() {{
    host_frames = host_table[{frames}];
    host_channels = host_table[{channels}];
    host_rate = f32(host_table[{rate}]);
    host_turns = i32(host_table[{turns}]);
}}
fn host_spent() -> bool {{ host_turns -= 1; return host_turns < 0; }}
fn host_put(frame: u32, channel: u32, value: f32) {{
    if frame >= host_frames || channel >= host_channels {{ return; }}
    let place = (host_table[{place}] + frame) % host_table[{length}];
    let at = place * host_table[{frame_step}] + channel * host_table[{channel_step}];
    host_told[at] = select(value, bitcast<f32>(host_table[{broken}]), host_turns < 0);
}}
fn host_place(cursor: u32, frame: i32) -> u32 {{
    let length = host_table[cursor + 1u];
    return (host_table[cursor] + u32(frame + i32(length))) % length;
}}
fn host_segment(run: u32, frame: i32) -> u32 {{
    let first = host_table[run];
    var low = 0u;
    var high = host_table[run + 1u];
    for (var turn = 0u; turn < 32u; turn++) {{
        if high - low <= 1u {{ break; }}
        let middle = (low + high) / 2u;
        if bitcast<i32>(host_table[first + middle * {segment}u]) <= frame {{ low = middle; }} else {{ high = middle; }}
    }}
    return first + low * {segment}u;
}}
fn host_value(run: u32, frame: i32) -> f32 {{
    let at = host_segment(run, frame);
    let length = host_table[at + 2u];
    let before = bitcast<f32>(host_table[at + 3u]);
    if length == 0u {{ return before; }}
    let passed = f32(frame - bitcast<i32>(host_table[at + 1u]));
    return before + (bitcast<f32>(host_table[at + 4u]) - before) * (passed / f32(length));
}}
fn host_phase(run: u32, frame: i32) -> u32 {{
    let at = host_segment(run, frame);
    let passed = u32(frame - bitcast<i32>(host_table[at]));
    let steady = host_table[at + 5u] + host_table[at + 6u] * passed;
    let ramp = bitcast<f32>(host_table[at + 7u]);
    if ramp == 0.0 {{ return steady; }}
    let extra = ramp * f32(passed) * (f32(passed) - 1.0) * 0.5;
    return steady + u32((extra - floor(extra)) * 4294967296.0);
}}
{math}",
        math = wave::WGSL,
    )
}

/// Слово из текста автора и то, чем оно становится.
pub(super) fn renamed(word: &str, prefix: &str) -> String {
    match word {
        "frames" => "host_frames".into(),
        "channels" => "host_channels".into(),
        "rate" => "host_rate".into(),
        "sine" => "host_sine".into(),
        "noise" => "host_noise".into(),
        "put" => "host_put".into(),
        _ => format!("{prefix}{word}"),
    }
}

/// Функции за словами узла. `prefix` — приставка его имён, `heard` — источники входов, `kept` — буферы памяти.
pub(super) fn functions(
    node: &Node,
    prefix: &str,
    table: &NodeTable,
    heard: &[Heard],
    kept: &[String],
) -> String {
    let mut text = String::new();
    // Запись в строку не бывает неудачной.
    let _ = own_words(&mut text, prefix, table);
    for (index, knob) in node.knobs().iter().enumerate() {
        let (name, run) = (knob.field(), table.knob(index));
        let _ = writeln!(
            text,
            "fn {prefix}{name}(frame: u32) -> f32 {{ return host_value({run}u, i32(frame)); }}"
        );
        if node.accumulates(knob.id()) {
            let _ = writeln!(
                text,
                "fn {prefix}{name}_phase(frame: u32) -> u32 {{ return host_phase({run}u, i32(frame)); }}"
            );
        }
    }
    for (index, (port, source)) in node.inputs().iter().zip(heard).enumerate() {
        let (name, cursor) = (field(port.id), table.input(index));
        let body = match source {
            Heard::Silence => "return 0.0;".to_owned(),
            Heard::Neighbour(neighbour) => {
                format!("return {neighbour}sound(u32(frame), channel);")
            }
            Heard::Ring(buffer) => format!(
                "return {buffer}[host_place({cursor}u, frame) * host_channels + min(channel, host_channels - 1u)];"
            ),
        };
        let _ = writeln!(
            text,
            "fn {prefix}{name}_at(frame: i32, channel: u32) -> f32 {{ {body} }}
fn {prefix}{name}(frame: u32, channel: u32) -> f32 {{ return {prefix}{name}_at(i32(frame), channel); }}"
        );
    }
    for (index, (memory, buffer)) in node.memories().iter().zip(kept).enumerate() {
        let (name, cursor) = (field(memory.id), table.memory(index));
        // У кольца место — номер отсчёта, у ячеек — их собственный номер.
        let (kind, place) = match memory.shape {
            MemoryShape::Ring(_) => ("i32", format!("host_place({cursor}u, at)")),
            MemoryShape::Cells(_) => ("u32", format!("min(at, host_table[{cursor} + 1u] - 1u)")),
        };
        let index = format!("{place} * host_channels + min(channel, host_channels - 1u)");
        let _ = writeln!(
            text,
            "fn {prefix}{name}(at: {kind}, channel: u32) -> f32 {{ return {buffer}[{index}]; }}
fn {prefix}set_{name}(at: {kind}, channel: u32, value: f32) {{ {buffer}[{index}] = value; }}"
        );
    }
    text
}

fn own_words(text: &mut String, prefix: &str, table: &NodeTable) -> std::fmt::Result {
    let (seed, moment) = (table.seed(), table.moment());
    let (hits, count) = (table.hits(), table.hit_count());
    let hit = table::HIT_WORDS;
    write!(
        text,
        "fn {prefix}seed() -> u32 {{ return host_table[{seed}]; }}
fn {prefix}moment(frame: u32) -> u32 {{ return host_table[{moment}] + frame; }}
fn {prefix}hits() -> u32 {{ return host_table[{count}]; }}
fn {prefix}host_hit(index: u32, word: u32) -> u32 {{ return host_table[host_table[{hits}] + index * {hit}u + word]; }}
fn {prefix}hit_age(index: u32, frame: u32) -> i32 {{
    let began = bitcast<i32>({prefix}host_hit(index, 0u));
    let until = bitcast<i32>({prefix}host_hit(index, 1u));
    return select(-1, i32(frame) - began, i32(frame) >= began && i32(frame) < until);
}}
fn {prefix}hit_seed(index: u32) -> u32 {{ return {prefix}host_hit(index, 2u); }}
fn {prefix}hit_strength(index: u32) -> f32 {{ return bitcast<f32>({prefix}host_hit(index, 3u)); }}
"
    )
}

/// Главная функция прохода. `prefix` — приставка узла, который отдаёт звук наружу.
pub(super) fn main(over: Over, prefix: &str) -> String {
    match over {
        Over::Frames => format!(
            "@compute @workgroup_size({}) fn main(@builtin(global_invocation_id) id: vec3u) {{
    host_begin();
    if id.x < host_frames && id.y < host_channels {{ host_put(id.x, id.y, {prefix}sound(id.x, id.y)); }}
}}
",
            super::FRAMES_AT_ONCE
        ),
        Over::Channels => format!(
            "@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3u) {{
    host_begin();
    if id.x < host_channels {{ {prefix}run(id.x); }}
}}
"
        ),
    }
}
