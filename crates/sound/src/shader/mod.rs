//! Готовый текст шейдера для каждого прохода графа.
//!
//! Крейт не собирает его и видеокарты не знает: наружу уходят текст, список буферов и таблица чисел. Проверить
//! узел на настоящей карте — дело того, кто её держит.
mod source;
mod table;
pub(crate) mod words;

pub use table::{CARRYING_WORDS, NodeNumbers, Table, TableOverflow, Told, write_carrying};

use crate::{
    graph::{CheckedGraph, Source, Step},
    node::{NodeKind, Over},
};
use thiserror::Error;
use words::Heard;

/// Нитей в одной группе у прохода по отсчётам: столько удобно любой карте.
pub const FRAMES_AT_ONCE: u32 = 64;

/// Почему из текста узла не вышло шейдера. Тексты английские: их видит автор узла.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ShaderRefusal {
    #[error("node.wgsl: `{0}` is not allowed in a sound node")]
    Forbidden(String),
    #[error("node.wgsl: `{0}` is provided by the program, choose another name")]
    NameTaken(String),
    #[error("node.wgsl: {}", main_wanted(*.0))]
    NoMain(Over),
    #[error("node.wgsl: a loop has no body")]
    LoopWithoutBody,
    #[error("node.wgsl: the function `{function}` is too long with its nested calls")]
    TooLong { function: String },
    #[error("node.wgsl: the function `{function}` calls itself")]
    CallsItself { function: String },
}

const fn main_wanted(over: Over) -> &'static str {
    match over {
        Over::Frames => "define `fn sound(frame: u32, channel: u32) -> f32`",
        Over::Channels => "define `fn run(channel: u32)` and give every frame to `put`",
    }
}

/// Что шейдер делает с буфером.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    Reads,
    Writes,
}

/// Буфер прохода. Номера привязок — места в списке.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Таблица чисел блока.
    Table,
    /// Звук снаружи или кольцо другого узла.
    Heard(Source),
    /// Ответ прохода.
    Told,
    /// Память узла: место узла в порядке счёта и номер его памяти.
    Kept { step: usize, memory: usize },
}

impl Binding {
    pub const fn reach(self) -> Reach {
        match self {
            Self::Table | Self::Heard(_) => Reach::Reads,
            Self::Told | Self::Kept { .. } => Reach::Writes,
        }
    }
}

/// Проход: один шейдер для одного или нескольких слитых узлов.
#[derive(Clone, Debug, PartialEq)]
pub struct PassShader {
    /// Имена узлов: по ним проход узнают в замерах и ошибках.
    pub label: String,
    pub wgsl: String,
    pub bindings: Vec<Binding>,
    /// Места узлов в порядке счёта. Последний отдаёт звук наружу.
    pub nodes: Vec<usize>,
    pub table: Table,
    over: Over,
}

impl PassShader {
    /// Собирает проход из узлов `nodes`: их назвал [`CheckedGraph::passes`].
    pub fn assemble(graph: &CheckedGraph, nodes: &[usize]) -> Result<Self, ShaderRefusal> {
        let steps: Vec<&Step> = nodes.iter().map(|place| &graph.steps()[*place]).collect();
        let table = Table::new(steps.iter().map(|step| &step.node));
        let root = nodes.last().copied();
        let mut bindings = vec![Binding::Table];
        let mut texts = Vec::new();
        for (index, step) in steps.iter().enumerate() {
            let heard = step.wires.iter().map(|wire| match wire {
                None => Heard::Silence,
                // Своё же прошлое узел читает из того буфера, в который пишет.
                Some(wire) if root.map(Source::Step) == Some(wire.source) => {
                    Heard::Ring("host_told".into())
                }
                Some(wire) => match neighbour(wire.source, &nodes[..index]) {
                    Some(at) => Heard::Neighbour {
                        prefix: prefix(at),
                        rises: makes_sound(steps[at]),
                    },
                    None => {
                        let binding = Binding::Heard(wire.source);
                        let known = bindings.iter().position(|known| *known == binding);
                        let at = known.unwrap_or_else(|| {
                            bindings.push(binding);
                            bindings.len() - 1
                        });
                        Heard::Ring(format!("host_heard_{at}"))
                    }
                },
            });
            let heard: Vec<Heard> = heard.collect();
            texts.push((index, *step, heard));
        }
        bindings.push(Binding::Told);
        let mut wgsl = String::new();
        // Текст автора идёт первым: у прохода из одного узла номера строк в ошибках — это строки его файла.
        for (index, step, _) in &texts {
            let node = &step.node;
            let words = words::of(&node.vocabulary());
            wgsl += &source::rewritten(node.shader(), &prefix(*index), &words, node.over())?;
        }
        for (index, step, heard) in &texts {
            let place = nodes[*index];
            let kept = (0..step.node.memories().len()).map(|memory| {
                bindings.push(Binding::Kept {
                    step: place,
                    memory,
                });
                format!("host_kept_{}", bindings.len() - 1)
            });
            let kept: Vec<String> = kept.collect();
            let own = &table.nodes[*index];
            wgsl += &words::functions(&step.node, &prefix(*index), own, heard, &kept);
        }
        let over = steps.last().map_or(Over::Frames, |step| step.node.over());
        wgsl += &declarations(&bindings);
        wgsl += &words::common();
        let prefixes: Vec<String> = (0..nodes.len()).map(prefix).collect();
        let rises = steps.last().is_some_and(|step| makes_sound(step));
        wgsl += &words::main(over, &prefixes, rises);
        let names: Vec<&str> = steps.iter().map(|step| step.node.id().as_str()).collect();
        Ok(Self {
            label: names.join(" + "),
            wgsl,
            bindings,
            nodes: nodes.to_vec(),
            table,
            over,
        })
    }

    /// Имя функции, с которой шейдер начинается.
    pub const ENTRY: &str = "main";

    /// Сколько групп запустить для блока.
    pub const fn groups(&self, frames: u32, channels: u32) -> [u32; 3] {
        match self.over {
            Over::Frames => [frames.div_ceil(FRAMES_AT_ONCE), channels, 1],
            Over::Channels => [channels, 1, 1],
        }
    }
}

/// Делает ли узел звук сам: такой в начале звучания нарастает.
fn makes_sound(step: &Step) -> bool {
    step.node.kind() == NodeKind::Generator
}

fn prefix(index: usize) -> String {
    format!("n{index}_")
}

/// Номер источника среди узлов этого же прохода.
fn neighbour(source: Source, nodes: &[usize]) -> Option<usize> {
    let Source::Step(place) = source else {
        return None;
    };
    nodes.iter().position(|known| *known == place)
}

fn declarations(bindings: &[Binding]) -> String {
    let lines = bindings.iter().enumerate().map(|(at, binding)| {
        let (name, item) = match binding {
            Binding::Table => ("host_table".to_owned(), "u32"),
            Binding::Heard(_) => (format!("host_heard_{at}"), "f32"),
            Binding::Told => ("host_told".to_owned(), "f32"),
            Binding::Kept { .. } => (format!("host_kept_{at}"), "f32"),
        };
        let access = match binding.reach() {
            Reach::Reads => "read",
            Reach::Writes => "read_write",
        };
        format!("@group(0) @binding({at}) var<storage, {access}> {name}: array<{item}>;\n")
    });
    lines.collect()
}

/// Проход, который только перекладывает звук из одного буфера в другой. Нужен на краях графа: когда вход
/// читают с задержкой или когда ответ графа слышит ещё и он сам.
#[must_use]
pub fn carrying_shader() -> String {
    format!(
        "@group(0) @binding(0) var<storage, read> host_table: array<u32>;
@group(0) @binding(1) var<storage, read> host_heard: array<f32>;
@group(0) @binding(2) var<storage, read_write> host_told: array<f32>;
{common}@compute @workgroup_size({FRAMES_AT_ONCE}) fn main(@builtin(global_invocation_id) id: vec3u) {{
    host_begin();
    if id.x >= host_frames || id.y >= host_channels {{ return; }}
    let place = host_place(host_cursor({cursor}u), i32(id.x));
    host_put(id.x, id.y, host_heard[place * host_channels + id.y]);
}}
",
        common = words::common(),
        cursor = table::CARRIED,
    )
}
