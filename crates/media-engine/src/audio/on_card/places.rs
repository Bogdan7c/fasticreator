//! Где что лежит в видеопамяти: кольца узлов, их память и места блоков.
//!
//! Всё это — части трёх буферов, которые занимаются один раз, до звучания. Кольца и память живут в одном буфере
//! видеопамяти: следующий проход читает тот же диапазон, в который писал прошлый. Вход и выход лежат в памяти,
//! которую видят и процессор, и шейдер.
use super::workshop::Card;
use gpu::{Buffer, Gpu, HostInput, HostOutput, Purpose};
use sound::{
    CheckedGraph, Cursor, SampleRate, Source, Timing, memory_length,
    shader::{Binding, CARRYING_WORDS, Told},
};
use std::ops::Range;

const SAMPLE_BYTES: u64 = size_of::<f32>() as u64;

/// Раздаёт места подряд, каждое — с адреса, который годится видеокарте.
struct Allotment {
    step: u64,
    end: u64,
}

impl Allotment {
    fn new(gpu: &Gpu) -> Self {
        Self {
            step: gpu.part_step(),
            end: 0,
        }
    }

    /// `items` чисел по четыре байта.
    fn take(&mut self, items: u64) -> Range<u64> {
        let start = self.end.next_multiple_of(self.step);
        self.end = start + items.max(1) * SAMPLE_BYTES;
        start..self.end
    }
}

/// Кольцо отсчётов или память узла внутри общего буфера.
#[derive(Clone)]
pub(super) struct Kept {
    pub(super) buffer: Buffer,
    pub(super) bytes: Range<u64>,
    /// Длина в отсчётах.
    pub(super) length: u32,
}

/// Места одного блока.
pub(super) struct SlotPlaces {
    /// Где вход и таблицы лежат в общем буфере входа.
    pub(super) entry: Range<u64>,
    pub(super) tables: Vec<Range<u64>>,
    pub(super) told: Range<u64>,
    entry_part: Buffer,
    table_parts: Vec<Buffer>,
    told_part: Buffer,
}

/// Что нужно знать, чтобы занять память.
#[derive(Clone, Copy)]
pub(super) struct Room<'a> {
    pub(super) graph: &'a CheckedGraph,
    pub(super) timing: &'a Timing,
    pub(super) channels: u16,
    pub(super) longest_block: u32,
    pub(super) slots: usize,
}

pub(super) struct Places {
    /// Кольца, память и всё, что переживает блок.
    pub(super) store: Buffer,
    pub(super) input: HostInput,
    pub(super) output: HostOutput,
    pub(super) slots: Vec<SlotPlaces>,
    /// Кольцо входа. `None` — вход читают прямо с места, где его оставил процессор.
    pub(super) entry_ring: Option<Kept>,
    /// Кольцо ответа каждого узла, который отдаёт звук соседнему проходу.
    rings: Vec<Option<Kept>>,
    memories: Vec<Vec<Kept>>,
    exit: usize,
}

impl Places {
    pub(super) fn new(card: &Card, room: Room<'_>) -> gpu::Result<Self> {
        let Room {
            graph,
            timing,
            channels,
            longest_block,
            slots,
        } = room;
        let gpu = &card.gpu;
        let samples = |frames: u32| u64::from(frames) * u64::from(channels);
        let mut layout = Allotment::new(gpu);
        let ring = |layout: &mut Allotment, source| {
            let length = timing.ring_length(graph, source, longest_block);
            (layout.take(samples(length)), length)
        };
        // Пока вход слышат только на его месте, отдельное кольцо ему не нужно: проход читает его с места.
        let is_entry_kept = timing.ring_length(graph, Source::Entry, longest_block) > longest_block;
        let entry_ring = is_entry_kept.then(|| ring(&mut layout, Source::Entry));
        let exit = graph.exit();
        let is_heard = |place: usize| {
            let mut wires = graph.wires();
            wires.any(|(_, wire)| wire.source == Source::Step(place))
        };
        let roots = card
            .passes
            .iter()
            .filter_map(|pass| pass.shader.nodes.last());
        let roots: Vec<usize> = roots.copied().collect();
        let rings: Vec<_> = (0..graph.steps().len())
            .map(|place| {
                let is_passed_on = roots.contains(&place) && is_heard(place);
                is_passed_on.then(|| ring(&mut layout, Source::Step(place)))
            })
            .collect();
        let memories: Vec<Vec<_>> = graph
            .steps()
            .iter()
            .map(|step| {
                let own = step.node.memories().iter().map(|memory| {
                    let length =
                        memory_length(&memory.shape, &step.node, timing.rate, longest_block);
                    let lanes = u64::from(memory.lanes);
                    (layout.take(samples(length) * lanes), length)
                });
                own.collect()
            })
            .collect();
        let store = gpu.create_storage(Purpose::Sound, layout.end)?;
        let kept = |(bytes, length): (Range<u64>, u32)| -> gpu::Result<Kept> {
            Ok(Kept {
                buffer: store.part(bytes.clone())?,
                bytes,
                length,
            })
        };
        let (input, output, slots) = slot_places(card, room, slots)?;
        Ok(Self {
            entry_ring: entry_ring.map(kept).transpose()?,
            rings: rings
                .into_iter()
                .map(|ring| ring.map(kept).transpose())
                .collect::<gpu::Result<_>>()?,
            memories: memories
                .into_iter()
                .map(|own| own.into_iter().map(kept).collect())
                .collect::<gpu::Result<_>>()?,
            store,
            input,
            output,
            slots,
            exit,
        })
    }

    /// Буфер, который проход видит под этим номером.
    pub(super) fn bound(&self, binding: Binding, root: usize, pass: usize, slot: usize) -> &Buffer {
        let slot = &self.slots[slot];
        match binding {
            Binding::Table => &slot.table_parts[pass],
            Binding::Heard(Source::Entry) => match &self.entry_ring {
                Some(ring) => &ring.buffer,
                None => &slot.entry_part,
            },
            // Кольца нет только у выхода, который никто внутри графа не слышит.
            Binding::Heard(Source::Step(place)) => match &self.rings[place] {
                Some(ring) => &ring.buffer,
                None => &slot.told_part,
            },
            Binding::Told => match &self.rings[root] {
                Some(ring) => &ring.buffer,
                None => &slot.told_part,
            },
            Binding::Kept { step, memory } => &self.memories[step][memory].buffer,
        }
    }

    /// Длина кольца, из которого читают этот источник.
    pub(super) fn heard_length(&self, source: Source, block_frames: u32) -> u32 {
        let ring = match source {
            Source::Entry => self.entry_ring.as_ref(),
            Source::Step(place) => self.rings[place].as_ref(),
        };
        ring.map_or(block_frames, |ring| ring.length)
    }

    pub(super) fn memory_lengths(&self, step: usize) -> impl Iterator<Item = u32> + '_ {
        self.memories[step].iter().map(|memory| memory.length)
    }

    /// Куда пишет узел `root`: в своё кольцо или прямо в память процессора.
    pub(super) fn told(&self, root: usize, block: &sound::Block) -> Told {
        match &self.rings[root] {
            Some(ring) => Told {
                cursor: Cursor::of_frame(block.first_frame, ring.length),
                strides: [block.layout.channels(), 1],
            },
            None => straight_out(block),
        }
    }

    /// Кольцо выхода, если граф слышит собственный ответ: тогда наружу его перекладывает отдельный проход.
    pub(super) fn exit_ring(&self) -> Option<&Kept> {
        self.rings[self.exit].as_ref()
    }

    pub(super) fn parts(&self, slot: usize) -> SlotParts<'_> {
        let slot = &self.slots[slot];
        SlotParts {
            entry: &slot.entry_part,
            tables: &slot.table_parts,
            told: &slot.told_part,
        }
    }
}

/// Места блока так, как их видят проходы.
pub(super) struct SlotParts<'a> {
    pub(super) entry: &'a Buffer,
    pub(super) tables: &'a [Buffer],
    pub(super) told: &'a Buffer,
}

/// Ответ ложится в место блока с самого начала, в раскладке получателя.
pub(super) fn straight_out(block: &sound::Block) -> Told {
    Told {
        cursor: Cursor {
            place: 0,
            length: block.frames,
        },
        strides: block.layout.strides(block.frames as usize),
    }
}

/// Таблиц у блока: по одной на проход и две на переносчиков, на входе и на выходе.
pub(super) const CARRIERS: usize = 2;

fn slot_places(
    card: &Card,
    room: Room<'_>,
    slots: usize,
) -> gpu::Result<(HostInput, HostOutput, Vec<SlotPlaces>)> {
    let gpu = &card.gpu;
    let samples = u64::from(room.longest_block) * u64::from(room.channels);
    let (mut inward, mut outward) = (Allotment::new(gpu), Allotment::new(gpu));
    let ranges: Vec<_> = (0..slots)
        .map(|_| {
            let entry = inward.take(samples);
            let own = card.passes.iter();
            let own = own.map(|pass| pass.shader.table.words(room.longest_block));
            let words = own.chain([CARRYING_WORDS; CARRIERS]);
            let tables: Vec<_> = words.map(|words| inward.take(words as u64)).collect();
            (entry, tables, outward.take(samples))
        })
        .collect();
    let input = gpu.create_host_input(Purpose::Sound, inward.end)?;
    let output = gpu.create_host_output(Purpose::Sound, outward.end)?;
    let places = ranges.into_iter().map(|(entry, tables, told)| {
        let parts = tables
            .iter()
            .map(|bytes| input.buffer().part(bytes.clone()));
        Ok(SlotPlaces {
            entry_part: input.buffer().part(entry.clone())?,
            table_parts: parts.collect::<gpu::Result<_>>()?,
            told_part: output.buffer().part(told.clone())?,
            entry,
            tables,
            told,
        })
    });
    let places = places.collect::<gpu::Result<_>>()?;
    Ok((input, output, places))
}

/// Частота, которую просит звуковая карта или файл. Нулевой не бывает: такую берут за единицу.
pub(super) fn sample_rate(hertz: u32) -> SampleRate {
    SampleRate::new(hertz.max(1)).unwrap_or(ONE_HERTZ)
}

const ONE_HERTZ: SampleRate = match SampleRate::new(1) {
    Some(rate) => rate,
    None => unreachable!(),
};

impl Places {
    /// Где лежит ответ узла.
    pub(super) fn home_of(&self, step: usize) -> (super::line::Store, Range<u64>) {
        use super::line::Store;
        match &self.rings[step] {
            Some(ring) => (Store::VideoMemory, ring.bytes.clone()),
            None => (Store::HostOutput, self.slots[0].told.clone()),
        }
    }

    pub(super) fn memory(&self, step: usize, memory: usize) -> &Kept {
        &self.memories[step][memory]
    }
}
