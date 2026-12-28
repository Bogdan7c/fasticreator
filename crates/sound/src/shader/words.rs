//! Слова, которые видит шейдер узла, и функции за ними.
//!
//! Автор пишет обычный WGSL без единой привязки: ни номеров буферов, ни чужой памяти он не видит. Имена в его
//! тексте получают приставку узла, поэтому несколько узлов уживаются в одном шейдере.
use super::table::{self, NodeTable};
use crate::{
    node::{Carried, MemoryShape, Node, Over, Vocabulary},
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
    // Затухание, одинаковое у видеокарты и процессора.
    "fall",
    // Удары, которые звучат в этом блоке.
    "hits",
    "hit_age",
    "hit_strength",
    "hit_seed",
    "hit_fade",
    // Ноты, которые звучат в этом блоке.
    "notes",
    "note_age",
    "note_released",
    "note_pitch",
    "note_hertz",
    "note_phase",
    "note_strength",
    "note_seed",
    "note_fade",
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

/// Слова этого узла: ручки, входы, память и числа, которые несут удары и ноты.
pub(crate) fn of(node: &Vocabulary<'_>) -> Vec<String> {
    let mut words: Vec<String> = node.knobs.iter().map(Knob::field).collect();
    words.extend(node.accumulated.iter().map(|id| phase_of(&field(*id))));
    for port in node.inputs {
        let name = field(port.id);
        words.push(format!("{name}_at"));
        words.push(name);
    }
    for memory in node.memories {
        let name = field(memory.id);
        words.push(format!("set_{name}"));
        words.push(name);
    }
    for (voice, carried) in [("hit", node.hits), ("note", node.notes)] {
        for number in carried {
            let name = format!("{voice}_{}", field(number.id));
            words.extend(number.has_phase.then(|| phase_of(&name)));
            words.push(name);
        }
    }
    words
}

fn phase_of(name: &str) -> String {
    format!("{name}_phase")
}

/// Откуда узел берёт вход.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Heard {
    /// Вход не соединён.
    Silence,
    /// Буфер с этим именем.
    Ring(String),
    /// Сосед из того же прохода.
    Neighbour {
        prefix: String,
        /// Он делает звук сам, и в начале звучания тот нарастает.
        rises: bool,
    },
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
    let [onset, onset_length] = [table::ONSET_PLACE, table::ONSET_LENGTH];
    let segment = table::SEGMENT_WORDS;
    format!(
        "var<private> host_frames: u32;
var<private> host_channels: u32;
var<private> host_rate: f32;
var<private> host_turns: i32;
var<private> host_out: vec4u;
var<private> host_broken: u32;
var<private> host_onset: vec2i;
var<private> host_rises: bool;
fn host_begin() {{
    host_frames = host_table[{frames}];
    host_channels = host_table[{channels}];
    host_rate = f32(host_table[{rate}]);
    host_turns = i32(host_table[{turns}]);
    host_out = vec4u(host_table[{place}], host_table[{length}], host_table[{frame_step}], host_table[{channel_step}]);
    host_broken = host_table[{broken}];
    host_onset = vec2i(bitcast<i32>(host_table[{onset}]), bitcast<i32>(host_table[{onset_length}]));
}}
fn host_risen(frame: i32) -> f32 {{
    if host_onset.y == 0 {{ return 1.0; }}
    // Начало бывает так давно, что разность не помещается в число: дальше длины она и не нужна.
    if host_onset.x < -host_onset.y {{ return 1.0; }}
    return clamp(f32(frame - host_onset.x + 1) / f32(host_onset.y), 0.0, 1.0);
}}
fn host_spent() -> bool {{ host_turns -= 1; return host_turns < 0; }}
fn host_put(frame: u32, channel: u32, value: f32) {{
    if frame >= host_frames || channel >= host_channels {{ return; }}
    let at = host_place(host_out.xy, i32(frame)) * host_out.z + channel * host_out.w;
    let risen = value * select(1.0, host_risen(i32(frame)), host_rises);
    host_told[at] = select(risen, bitcast<f32>(host_broken), host_turns < 0);
}}
fn host_cursor(at: u32) -> vec2u {{ return vec2u(host_table[at], host_table[at + 1u]); }}
fn host_place(cursor: vec2u, frame: i32) -> u32 {{
    let length = cursor.y;
    let place = i32(cursor.x) + frame;
    let ahead = select(place, place + i32(length), place < 0);
    let near = u32(select(ahead, ahead - i32(length), ahead >= i32(length)));
    // Дальше круга от блока заглядывает только узел с ошибкой: деление по кругу дорого, и остальные за него не платят.
    if near < length {{ return near; }}
    return near % length;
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
struct HostStretch {{
    begins: i32,
    until: i32,
    line_start: i32,
    line_length: f32,
    before: f32,
    rise: f32,
    phase: u32,
    phase_step: u32,
    phase_ramp: f32,
}}
fn host_stretch(run: u32, frame: i32) -> HostStretch {{
    let at = host_segment(run, frame);
    let next = at + {segment}u;
    let is_last = next >= host_table[run] + host_table[run + 1u] * {segment}u;
    let before = bitcast<f32>(host_table[at + 3u]);
    return HostStretch(
        bitcast<i32>(host_table[at]),
        select(bitcast<i32>(host_table[select(next, at, is_last)]), 2147483647, is_last),
        bitcast<i32>(host_table[at + 1u]),
        f32(host_table[at + 2u]),
        before,
        bitcast<f32>(host_table[at + 4u]) - before,
        host_table[at + 5u],
        host_table[at + 6u],
        bitcast<f32>(host_table[at + 7u]),
    );
}}
fn host_value(stretch: HostStretch, frame: i32) -> f32 {{
    if stretch.line_length == 0.0 {{ return stretch.before; }}
    let passed = f32(frame - stretch.line_start);
    return stretch.before + stretch.rise * (passed / stretch.line_length);
}}
fn host_phase(stretch: HostStretch, frame: i32) -> u32 {{
    let passed = u32(frame - stretch.begins);
    let steady = stretch.phase + stretch.phase_step * passed;
    if stretch.phase_ramp == 0.0 {{ return steady; }}
    let extra = stretch.phase_ramp * f32(passed) * (f32(passed) - 1.0) * 0.5;
    return steady + u32((extra - floor(extra)) * 4294967296.0);
}}
fn host_pairs(count: u32) -> u32 {{
    if count % 2u == 0u {{ return (count / 2u) * (count - 1u); }}
    return count * ((count - 1u) / 2u);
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
        "fall" => "host_fall".into(),
        "put" => "host_put".into(),
        _ => format!("{prefix}{word}"),
    }
}

/// Функции за словами узла. `prefix` — приставка его имён, `heard` — источники входов, `kept` — буферы памяти.
///
/// Всё, что за блок не меняется, шейдер читает из таблицы один раз, в `host_begin` узла, и держит у себя. Обращение к памяти
/// видеокарты стоит сотен действий, а узел, который идёт по отсчётам подряд, повторял бы его тысячи раз за блок.
pub(super) fn functions(
    node: &Node,
    prefix: &str,
    table: &NodeTable,
    heard: &[Heard],
    kept: &[String],
) -> String {
    let mut text = String::new();
    let mut begin = String::new();
    // Запись в строку не бывает неудачной.
    let _ = own_words(&mut text, &mut begin, node, prefix, table);
    for (index, knob) in node.knobs().iter().enumerate() {
        let (name, run) = (knob.field(), table.knob(index));
        // Кусок кривой ищут заново, только когда прошлый кончился.
        let held = format!("{prefix}host_held_{index}");
        let _ = writeln!(
            text,
            "var<private> {held}: HostStretch;
fn {held}_at(frame: i32) {{
    if frame >= {held}.until || frame < {held}.begins {{ {held} = host_stretch({run}u, frame); }}
}}
fn {prefix}{name}(frame: u32) -> f32 {{ {held}_at(i32(frame)); return host_value({held}, i32(frame)); }}"
        );
        if node.accumulates(knob.id()) {
            let _ = writeln!(
                text,
                "fn {prefix}{name}_phase(frame: u32) -> u32 {{ {held}_at(i32(frame)); return host_phase({held}, i32(frame)); }}"
            );
        }
    }
    let mut cursor_of = |text: &mut String, kind: &str, index: usize, at: u32| {
        let name = format!("{prefix}host_{kind}_{index}");
        let _ = writeln!(text, "var<private> {name}: vec2u;");
        let _ = writeln!(begin, "    {name} = host_cursor({at}u);");
        name
    };
    for (index, (port, source)) in node.inputs().iter().zip(heard).enumerate() {
        let name = field(port.id);
        let body = match source {
            Heard::Silence => "return 0.0;".to_owned(),
            Heard::Neighbour { prefix, rises } => {
                let risen = if *rises { " * host_risen(frame)" } else { "" };
                format!("return {prefix}sound(u32(frame), channel){risen};")
            }
            Heard::Ring(buffer) => {
                let cursor = cursor_of(&mut text, "input", index, table.input(index));
                format!(
                    "return {buffer}[host_place({cursor}, frame) * host_channels + min(channel, host_channels - 1u)];"
                )
            }
        };
        let _ = writeln!(
            text,
            "fn {prefix}{name}_at(frame: i32, channel: u32) -> f32 {{ {body} }}
fn {prefix}{name}(frame: u32, channel: u32) -> f32 {{ return {prefix}{name}_at(i32(frame), channel); }}"
        );
    }
    for (index, (memory, buffer)) in node.memories().iter().zip(kept).enumerate() {
        let name = field(memory.id);
        let cursor = cursor_of(&mut text, "memory", index, table.memory(index));
        // У кольца место — номер отсчёта, у ячеек — их собственный номер.
        let (kind, place) = match memory.shape {
            MemoryShape::Ring(_) => ("i32", format!("host_place({cursor}, at)")),
            MemoryShape::Cells(_) => ("u32", format!("min(at, {cursor}.y - 1u)")),
        };
        let (lane, place) = match memory.lanes {
            1 => ("", place),
            lanes => (
                "lane: u32, ",
                format!("({place} * {lanes}u + min(lane, {}u))", lanes - 1),
            ),
        };
        let index = format!("{place} * host_channels + min(channel, host_channels - 1u)");
        let _ = writeln!(
            text,
            "fn {prefix}{name}(at: {kind}, {lane}channel: u32) -> f32 {{ return {buffer}[{index}]; }}
fn {prefix}set_{name}(at: {kind}, {lane}channel: u32, value: f32) {{ {buffer}[{index}] = value; }}"
        );
    }
    let _ = writeln!(text, "fn {prefix}host_begin() {{\n{begin}}}");
    text
}

fn own_words(
    text: &mut String,
    begin: &mut String,
    node: &Node,
    prefix: &str,
    table: &NodeTable,
) -> std::fmt::Result {
    let (seed, moment) = (table.seed(), table.moment());
    writeln!(
        text,
        "var<private> {prefix}host_own: vec2u;
fn {prefix}seed() -> u32 {{ return {prefix}host_own.x; }}
fn {prefix}moment(frame: u32) -> u32 {{ return {prefix}host_own.y + frame; }}"
    )?;
    writeln!(
        begin,
        "    {prefix}host_own = vec2u(host_table[{seed}], host_table[{moment}]);"
    )?;
    let vocabulary = node.vocabulary();
    let hits = VoiceWords {
        name: "hit",
        list: table.hits(),
        count: table.hit_count(),
        stride: table.hit_stride(),
        own_words: table::HIT_WORDS,
        carried: vocabulary.hits,
    };
    hits.write(text, begin, prefix)?;
    let notes = VoiceWords {
        name: "note",
        list: table.notes(),
        count: table.note_count(),
        stride: table.note_stride(),
        own_words: table::NOTE_WORDS,
        carried: vocabulary.notes,
    };
    notes.write(text, begin, prefix)?;
    write!(
        text,
        "fn {prefix}hit_fade(index: u32, frame: u32) -> f32 {{ return 1.0 - {prefix}host_hit_edge(index, 4u, frame); }}
fn {prefix}note_fade(index: u32, frame: u32) -> f32 {{
    let enters = select({prefix}host_note_edge(index, 6u, frame), 1.0, {prefix}host_note(index, 7u) == 0u);
    return enters * (1.0 - {prefix}host_note_edge(index, 4u, frame));
}}
fn {prefix}note_released(index: u32, frame: u32) -> i32 {{ return i32(frame) - bitcast<i32>({prefix}host_note(index, 8u)); }}
fn {prefix}note_pitch(index: u32) -> f32 {{ return bitcast<f32>({prefix}host_note(index, 9u)); }}
fn {prefix}note_hertz(index: u32, frame: u32) -> f32 {{
    let age = u32(max({prefix}note_age(index, frame), 0));
    let after = {prefix}host_note(index, 11u);
    let passed = min(max(age, after) - after, {prefix}host_note(index, 12u));
    let slid = f32(bitcast<i32>({prefix}host_note(index, 13u))) * f32(passed);
    return (f32({prefix}host_note(index, 10u)) + slid) * host_rate * (1.0 / 4294967296.0);
}}
fn {prefix}note_phase(index: u32, frame: u32, ratio: f32) -> u32 {{
    let age = u32(max({prefix}note_age(index, frame), 0));
    let steady = u32(f32({prefix}host_note(index, 10u)) * ratio) * age;
    let after = {prefix}host_note(index, 11u);
    let length = {prefix}host_note(index, 12u);
    if length == 0u || age <= after {{ return steady; }}
    let passed = age - after;
    let inside = min(passed, length);
    let slide = bitcast<u32>(i32(f32(bitcast<i32>({prefix}host_note(index, 13u))) * ratio));
    let rise = bitcast<u32>(i32(f32(bitcast<i32>({prefix}host_note(index, 14u))) * ratio));
    return steady + slide * host_pairs(inside) + rise * (passed - inside);
}}
"
    )
}

/// Слова, общие у ударов и нот. Первые шесть чисел голоса у них лежат одинаково: начало, конец, своё число, сила и
/// плавный край.
struct VoiceWords<'a> {
    name: &'a str,
    list: u32,
    count: u32,
    stride: u32,
    own_words: u32,
    carried: &'a [Carried],
}

impl VoiceWords<'_> {
    fn write(&self, text: &mut String, begin: &mut String, prefix: &str) -> std::fmt::Result {
        let Self {
            name,
            list,
            count,
            stride,
            own_words,
            carried,
        } = self;
        write!(
            text,
            "var<private> {prefix}host_{name}s: vec2u;
fn {prefix}{name}s() -> u32 {{ return {prefix}host_{name}s.y; }}
fn {prefix}host_{name}(index: u32, word: u32) -> u32 {{ return host_table[{prefix}host_{name}s.x + index * {stride}u + word]; }}
fn {prefix}{name}_age(index: u32, frame: u32) -> i32 {{
    let began = bitcast<i32>({prefix}host_{name}(index, 0u));
    let until = bitcast<i32>({prefix}host_{name}(index, 1u));
    return select(-1, i32(frame) - began, i32(frame) >= began && i32(frame) < until);
}}
fn {prefix}{name}_seed(index: u32) -> u32 {{ return {prefix}host_{name}(index, 2u); }}
fn {prefix}{name}_strength(index: u32) -> f32 {{ return bitcast<f32>({prefix}host_{name}(index, 3u)); }}
fn {prefix}host_{name}_edge(index: u32, word: u32, frame: u32) -> f32 {{
    let length = {prefix}host_{name}(index, word + 1u);
    if length == 0u {{ return 0.0; }}
    let passed = f32(i32(frame) - bitcast<i32>({prefix}host_{name}(index, word)));
    return clamp(passed / f32(length), 0.0, 1.0);
}}
"
        )?;
        writeln!(
            begin,
            "    {prefix}host_{name}s = vec2u(host_table[{list}], host_table[{count}]);"
        )?;
        for number in *carried {
            let (own, place) = (field(number.id), own_words + number.place);
            writeln!(
                text,
                "fn {prefix}{name}_{own}(index: u32) -> f32 {{ return bitcast<f32>({prefix}host_{name}(index, {place}u)); }}"
            )?;
            if number.has_phase {
                writeln!(
                    text,
                    "fn {prefix}{name}_{own}_phase(index: u32, frame: u32) -> u32 {{ return {prefix}host_{name}(index, {}u) * u32(max({prefix}{name}_age(index, frame), 0)); }}",
                    place + 1
                )?;
            }
        }
        Ok(())
    }
}

/// Главная функция прохода. `prefixes` — приставки узлов по порядку счёта; последний отдаёт звук наружу, и `rises` говорит,
/// делает ли он звук сам.
pub(super) fn main(over: Over, prefixes: &[String], rises: bool) -> String {
    let mut begin: String = prefixes
        .iter()
        .map(|prefix| format!("    {prefix}host_begin();\n"))
        .collect();
    if rises {
        begin += "    host_rises = true;\n";
    }
    let root = prefixes.last().map_or("", String::as_str);
    match over {
        Over::Frames => format!(
            "@compute @workgroup_size({}) fn main(@builtin(global_invocation_id) id: vec3u) {{
    host_begin();
{begin}    if id.x < host_frames && id.y < host_channels {{ host_put(id.x, id.y, {root}sound(id.x, id.y)); }}
}}
",
            super::FRAMES_AT_ONCE
        ),
        Over::Channels => format!(
            "@compute @workgroup_size(1) fn main(@builtin(global_invocation_id) id: vec3u) {{
    host_begin();
{begin}    if id.x < host_channels {{ {root}run(id.x); }}
}}
"
        ),
    }
}
