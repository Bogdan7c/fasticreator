//! Таблица чисел, которую процессор пишет к каждому проходу и блоку: что где лежит.
//!
//! Впереди общая шапка, за ней по куску на узел, а в конце — кривые ручек и удары, сколько их есть. Шейдер и
//! тот, кто таблицу пишет, берут места отсюда.
use crate::{
    node::Node,
    orders::{Cursor, Orders},
    score::Segment,
};

// Шапка прохода.
pub(super) const FRAMES: u32 = 0;
pub(super) const CHANNELS: u32 = 1;
pub(super) const RATE: u32 = 2;
pub(super) const TURNS: u32 = 3;
pub(super) const OUT_PLACE: u32 = 4;
pub(super) const OUT_LENGTH: u32 = 5;
pub(super) const OUT_FRAME_STEP: u32 = 6;
pub(super) const OUT_CHANNEL_STEP: u32 = 7;
/// Биты не-числа. Шейдер берёт их отсюда: написать не-число прямо в WGSL нельзя.
pub(super) const BROKEN: u32 = 8;
const HEADER: u32 = 9;

// Кусок узла: своё число, номер отсчёта, место ударов и сколько их, а дальше пары для входов, памяти и ручек.
const NODE_WORDS: u32 = 4;
const PAIR: u32 = 2;

/// Слов в одном куске кривой и в одном ударе.
pub(super) const SEGMENT_WORDS: u32 = 8;
pub(super) const HIT_WORDS: u32 = 4;

/// Где в таблице лежат числа одного узла.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NodeTable {
    base: u32,
    inputs: u32,
    memories: u32,
    knobs: u32,
    /// Сколько ударов узел слышит одновременно.
    most_hits: u32,
}

impl NodeTable {
    pub(super) const fn seed(&self) -> u32 {
        self.base
    }

    pub(super) const fn moment(&self) -> u32 {
        self.base + 1
    }

    pub(super) const fn hits(&self) -> u32 {
        self.base + 2
    }

    pub(super) const fn hit_count(&self) -> u32 {
        self.base + 3
    }

    pub(super) const fn input(&self, index: usize) -> u32 {
        self.base + NODE_WORDS + index as u32 * PAIR
    }

    pub(super) const fn memory(&self, index: usize) -> u32 {
        self.input(0) + (self.inputs + index as u32) * PAIR
    }

    pub(super) const fn knob(&self, index: usize) -> u32 {
        self.memory(0) + (self.memories + index as u32) * PAIR
    }

    const fn end(&self) -> u32 {
        self.knob(0) + self.knobs * PAIR
    }
}

/// Таблица целого прохода.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub(super) nodes: Vec<NodeTable>,
    fixed: u32,
}

/// Куда проход пишет ответ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Told {
    pub cursor: Cursor,
    /// Шаги до следующего отсчёта и до следующего канала: [`Layout::strides`](crate::Layout::strides).
    pub strides: [usize; 2],
}

/// Числа одного узла для таблицы.
#[derive(Clone, Copy)]
pub struct NodeNumbers<'a> {
    pub orders: &'a Orders,
    /// Откуда читать каждый вход; у входа без буфера — что угодно.
    pub inputs: &'a [Cursor],
    pub memories: &'a [Cursor],
}

/// Сколько оборотов достаётся всем циклам одного узла на отсчёт. Чужой цикл без конца иначе занял бы
/// видеокарту, и драйвер сбросил бы её. Предел защитный: настоящим узлам хватает сотен.
const TURNS_PER_FRAME: u32 = 4096;

impl Table {
    pub(super) fn new<'a>(nodes: impl Iterator<Item = &'a Node>) -> Self {
        let mut end = HEADER;
        let nodes = nodes.map(|node| {
            let table = NodeTable {
                base: end,
                inputs: node.inputs().len() as u32,
                memories: node.memories().len() as u32,
                knobs: node.knobs().len() as u32,
                most_hits: node.hits().map_or(0, |port| port.most),
            };
            end = table.end();
            table
        });
        Self {
            nodes: nodes.collect(),
            fixed: end,
        }
    }

    /// Сколько слов хватит таблице любого блока не длиннее `frames` отсчётов, если его длину проверил
    /// [`PlayedScore::fitting_block`](crate::PlayedScore::fitting_block).
    pub fn words(&self, frames: u32) -> usize {
        let growing = self.nodes.iter().map(|node| {
            let fresh = crate::score::CHANGES_AT_ONCE.min(frames);
            let segments = node.knobs * fresh * SEGMENT_WORDS;
            let hits = match node.most_hits {
                0 => 0,
                most => (most + fresh) * HIT_WORDS,
            };
            (segments + hits) as usize
        });
        self.fixed as usize + growing.sum::<usize>()
    }

    /// Пишет таблицу в начало `words` и отвечает, сколько слов заняла.
    pub fn write(&self, words: &mut [u32], told: Told, numbers: &[NodeNumbers<'_>]) -> usize {
        let Some(first) = numbers.first() else {
            return 0;
        };
        let orders = first.orders;
        let header = header([orders.frames, orders.channels, orders.hertz], told);
        words[..header.len()].copy_from_slice(&header);
        let mut rest = Rest {
            words,
            next: self.fixed as usize,
        };
        for (table, numbers) in self.nodes.iter().zip(numbers) {
            rest.node(table, numbers);
        }
        rest.next
    }
}

fn header([frames, channels, hertz]: [u32; 3], told: Told) -> [u32; HEADER as usize] {
    let turns = TURNS_PER_FRAME.saturating_mul(frames);
    [
        frames,
        channels,
        hertz,
        turns.min(i32::MAX.cast_unsigned()),
        told.cursor.place,
        told.cursor.length,
        told.strides[0] as u32,
        told.strides[1] as u32,
        f32::NAN.to_bits(),
    ]
}

/// Конец таблицы, куда складываются куски и удары.
struct Rest<'a> {
    words: &'a mut [u32],
    next: usize,
}

impl Rest<'_> {
    fn node(&mut self, table: &NodeTable, numbers: &NodeNumbers<'_>) {
        let orders = numbers.orders;
        self.words[table.seed() as usize] = orders.seed;
        // Младших 32 бит хватает: номер нужен шейдеру только как зерно случайности.
        self.words[table.moment() as usize] = orders.first_frame as u32;
        let cursors = [
            (table.input(0), numbers.inputs),
            (table.memory(0), numbers.memories),
        ];
        for (from, cursors) in cursors {
            for (index, cursor) in cursors.iter().enumerate() {
                self.pair(from + index as u32 * PAIR, cursor.place, cursor.length);
            }
        }
        for (index, run) in orders.knobs.iter().enumerate() {
            self.pair(table.knob(index), self.next as u32, run.len() as u32);
            for segment in &orders.segments[run.clone()] {
                self.push(words_of(segment));
            }
        }
        self.pair(table.hits(), self.next as u32, orders.hits.len() as u32);
        for hit in &orders.hits {
            self.push([
                hit.offset.cast_unsigned(),
                hit.until.cast_unsigned(),
                hit.seed,
                hit.strength.to_bits(),
            ]);
        }
    }

    fn pair(&mut self, at: u32, first: u32, second: u32) {
        let at = at as usize;
        self.words[at..at + 2].copy_from_slice(&[first, second]);
    }

    fn push<const WORDS: usize>(&mut self, words: [u32; WORDS]) {
        self.words[self.next..self.next + WORDS].copy_from_slice(&words);
        self.next += WORDS;
    }
}

fn words_of(segment: &Segment) -> [u32; SEGMENT_WORDS as usize] {
    [
        segment.begins.cast_unsigned(),
        segment.line_start.cast_unsigned(),
        segment.line_length,
        segment.from.to_bits(),
        segment.to.to_bits(),
        segment.phase.0,
        segment.phase_step.0,
        segment.phase_ramp.to_bits(),
    ]
}

/// Где у прохода-переносчика лежит место источника.
pub(super) const CARRIED: u32 = HEADER;
/// Слов в таблице переносчика.
pub const CARRYING_WORDS: usize = (HEADER + PAIR) as usize;

/// Пишет таблицу переносчика: сколько перенести, откуда и куда.
pub fn write_carrying(words: &mut [u32], block: &crate::Block, from: Cursor, told: Told) {
    let header = header(
        [
            block.frames,
            block.layout.channels() as u32,
            block.rate.hertz(),
        ],
        told,
    );
    words[..header.len()].copy_from_slice(&header);
    let at = header.len();
    words[at..at + 2].copy_from_slice(&[from.place, from.length]);
}
