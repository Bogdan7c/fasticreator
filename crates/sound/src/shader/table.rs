//! Таблица чисел, которую процессор пишет к каждому проходу и блоку: что где лежит.
//!
//! Впереди общая шапка, за ней по куску на узел, а в конце — кривые ручек, удары и ноты, сколько их есть. Шейдер и
//! тот, кто таблицу пишет, берут места отсюда.
use crate::{
    node::{Carried, Node},
    orders::{Cursor, Orders},
    score::{CHANGES_AT_ONCE, Hit, Segment, SoundingNote, hits_at_once, notes_at_once},
};
use thiserror::Error;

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
/// Плавное начало: место относительно блока и длина.
pub(super) const ONSET_PLACE: u32 = 9;
pub(super) const ONSET_LENGTH: u32 = 10;
const HEADER: u32 = 11;

// Кусок узла: своё число, номер отсчёта, место ударов и сколько их, то же про ноты, а дальше пары для входов, памяти и
// ручек.
const NODE_WORDS: u32 = 6;
const PAIR: u32 = 2;

/// Слов в одном куске кривой.
pub(super) const SEGMENT_WORDS: u32 = 8;
/// Слов в одном ударе и в одной ноте. За ними идут числа, которые голос несёт с собой.
pub(super) const HIT_WORDS: u32 = 6;
pub(super) const NOTE_WORDS: u32 = 15;

/// Где в таблице лежат числа одного узла.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct NodeTable {
    base: u32,
    inputs: u32,
    memories: u32,
    knobs: u32,
    hit_voices: VoiceTable,
    note_voices: VoiceTable,
}

/// Удары или ноты узла: сколько слов занимает один голос и сколько голосов бывает в блоке.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct VoiceTable {
    words: u32,
    room: u32,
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

    pub(super) const fn notes(&self) -> u32 {
        self.base + 4
    }

    pub(super) const fn note_count(&self) -> u32 {
        self.base + 5
    }

    /// Слов на один удар и на одну ноту.
    pub(super) const fn hit_stride(&self) -> u32 {
        self.hit_voices.words
    }

    pub(super) const fn note_stride(&self) -> u32 {
        self.note_voices.words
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

/// Числа блока не помещаются в место, отведённое таблице. Длину такого блока не проверили
/// [`PlayedScore::fitting_block`](crate::PlayedScore::fitting_block).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("the block needs {needed} words of numbers, there is room for {room}")]
pub struct TableOverflow {
    pub needed: usize,
    pub room: usize,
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
                hit_voices: node
                    .hits()
                    .map_or(VoiceTable::default(), |port| VoiceTable {
                        words: HIT_WORDS + Carried::total(&port.carried),
                        room: hits_at_once(port.most),
                    }),
                note_voices: node
                    .notes()
                    .map_or(VoiceTable::default(), |port| VoiceTable {
                        words: NOTE_WORDS + Carried::total(&port.carried),
                        room: notes_at_once(port.most),
                    }),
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
            let segments = node.knobs * CHANGES_AT_ONCE.min(frames) * SEGMENT_WORDS;
            let voices = [node.hit_voices, node.note_voices];
            let voices: u32 = voices.iter().map(|own| own.words * own.room).sum();
            (segments + voices) as usize
        });
        self.fixed as usize + growing.sum::<usize>()
    }

    /// Пишет таблицу в начало `words` и отвечает, сколько слов заняла. Когда места мало, не пишет ничего.
    pub fn write(
        &self,
        words: &mut [u32],
        told: Told,
        numbers: &[NodeNumbers<'_>],
    ) -> Result<usize, TableOverflow> {
        let Some(first) = numbers.first() else {
            return Ok(0);
        };
        let needed = self.fixed as usize + numbers.iter().map(growing_words).sum::<usize>();
        if needed > words.len() {
            let room = words.len();
            return Err(TableOverflow { needed, room });
        }
        let orders = first.orders;
        let shape = [orders.frames, orders.channels, orders.hertz];
        let header = header(shape, orders.onset, told);
        words[..header.len()].copy_from_slice(&header);
        let mut rest = Rest {
            words,
            next: self.fixed as usize,
        };
        for (table, numbers) in self.nodes.iter().zip(numbers) {
            rest.node(table, numbers);
        }
        Ok(rest.next)
    }
}

/// Сколько слов займут кривые, удары и ноты узла в этом блоке.
fn growing_words(numbers: &NodeNumbers<'_>) -> usize {
    let orders = numbers.orders;
    let segments = orders.segments.len() * SEGMENT_WORDS as usize;
    let hits = orders.hits.len() * HIT_WORDS as usize + orders.hit_words.len();
    let notes = orders.notes.len() * NOTE_WORDS as usize + orders.note_words.len();
    segments + hits + notes
}

fn header(
    [frames, channels, hertz]: [u32; 3],
    onset: (i32, u32),
    told: Told,
) -> [u32; HEADER as usize] {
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
        onset.0.cast_unsigned(),
        onset.1,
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
        let own = table.hit_stride() - table.hit_stride().min(HIT_WORDS);
        for (index, hit) in orders.hits.iter().enumerate() {
            self.push(words_of_hit(hit));
            self.carried(&orders.hit_words, index, own);
        }
        self.pair(table.notes(), self.next as u32, orders.notes.len() as u32);
        let own = table.note_stride() - table.note_stride().min(NOTE_WORDS);
        for (index, note) in orders.notes.iter().enumerate() {
            self.push(words_of_note(note));
            self.carried(&orders.note_words, index, own);
        }
    }

    /// Числа голоса номер `index`: по `own` слов на каждый.
    fn carried(&mut self, words: &[u32], index: usize, own: u32) {
        let own = own as usize;
        let from = index * own;
        self.words[self.next..self.next + own].copy_from_slice(&words[from..from + own]);
        self.next += own;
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

fn words_of_hit(hit: &Hit) -> [u32; HIT_WORDS as usize] {
    [
        hit.offset.cast_unsigned(),
        hit.until.cast_unsigned(),
        hit.seed,
        hit.strength.to_bits(),
        hit.leaves.from.cast_unsigned(),
        hit.leaves.frames,
    ]
}

fn words_of_note(note: &SoundingNote) -> [u32; NOTE_WORDS as usize] {
    let course = &note.course;
    [
        note.offset.cast_unsigned(),
        note.until.cast_unsigned(),
        note.seed,
        note.strength.to_bits(),
        note.leaves.from.cast_unsigned(),
        note.leaves.frames,
        note.enters.from.cast_unsigned(),
        note.enters.frames,
        note.let_go.cast_unsigned(),
        note.pitch.to_bits(),
        course.step,
        course.slides_after,
        course.slide_frames,
        course.slide_step.cast_unsigned(),
        course.rise.cast_unsigned(),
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
        // Переложенный звук уже нарос там, где его сделали.
        (0, 0),
        told,
    );
    words[..header.len()].copy_from_slice(&header);
    let at = header.len();
    words[at..at + 2].copy_from_slice(&[from.place, from.length]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Block, Course, Direction, Generation, Graph, Id, Layout, NodeKey, PlayedScore, Point,
        SampleRate, Score, Strike, TimedStep, Timing, TimingRequest, built_in_node,
        shader::PassShader,
    };

    const KEY: NodeKey = NodeKey(1);
    const WANTED: u32 = 4096;

    /// Удары и точки ручки на первых тысячах отсчётов: на каждом отсчёте столько ударов.
    fn crowded(strikes_a_frame: u64) -> Score {
        let rate = SampleRate::new(48_000).unwrap();
        let strikes = (0..strikes_a_frame * 3000).map(|number| Strike {
            id: number,
            at: rate.start_of((number / strikes_a_frame) as i64),
            strength: 1.0,
        });
        let points = (0..3000).map(|frame| Point {
            at: rate.start_of(frame),
            value: (frame % 100) as f32,
            course: Course::Line,
        });
        Score::default()
            .with_strikes(KEY, strikes.collect())
            .with_curve(KEY, Id::new("level").unwrap(), points.collect())
    }

    /// Какой бы частой ни была партитура, числа блока, длину которого проверили, помещаются в своё место. Числа
    /// блока, который не проверяли, туда не пишутся вовсе.
    #[test]
    fn a_checked_block_always_fits_and_an_unchecked_one_writes_nothing() {
        let graph = Graph {
            nodes: vec![(
                KEY,
                built_in_node(Id::new("impulses").unwrap()).unwrap().clone(),
            )],
            links: vec![],
            exit: KEY,
        };
        let checked = graph.check().unwrap();
        let rate = SampleRate::new(48_000).unwrap();
        for strikes_a_frame in [1, 3, 16, 50] {
            let score = PlayedScore::new(&checked, &crowded(strikes_a_frame), rate, 1e-4);
            let request = TimingRequest {
                rate,
                channels: 2,
                shortest_block: 64,
                quiet: 1e-4,
                peaks: &|key, knob| score.peak(key, knob),
            };
            let timing = Timing::measure(&checked, &request).unwrap();
            let table = PassShader::assemble(&checked, &[0]).unwrap().table;
            let write = |first_frame, frames, words: &mut [u32]| {
                let block = Block {
                    first_frame,
                    frames,
                    rate,
                    layout: Layout::interleaved(2),
                    direction: Direction::Forward,
                    generation: Generation::default(),
                    onset: crate::Onset::default(),
                };
                let node = TimedStep {
                    place: 0,
                    step: &checked.steps()[0],
                    timing: &timing.steps[0],
                };
                let mut orders = Orders::default();
                orders.collect(node, &block, &score);
                let told = Told {
                    cursor: Cursor::default(),
                    strides: [2, 1],
                };
                let numbers = NodeNumbers {
                    orders: &orders,
                    inputs: &[],
                    memories: &[],
                };
                table.write(words, told, &[numbers])
            };
            let room = table.words(WANTED);
            let mut first = 0;
            while first < 3000 {
                let frames = score.fitting_block(&timing, first, WANTED);
                let used = write(first, frames, &mut vec![0; room]);
                assert!(
                    used.is_ok_and(|used| used <= room),
                    "{used:?}, отсчёт {first}"
                );
                first += i64::from(frames);
            }
            let mut words = vec![7; room];
            let refusal = write(0, WANTED, &mut words);
            assert!(matches!(refusal, Err(TableOverflow { .. })), "{refusal:?}");
            assert!(words.iter().all(|word| *word == 7));
        }
    }
}
