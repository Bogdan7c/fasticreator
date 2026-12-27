//! Конвейер видеокарты: блок заходит входом и таблицей чисел, проходы передают его друг другу прямо в
//! видеопамяти, а последний пишет ответ в память, которую читает процессор.
//!
//! Процессор кладёт вход и по таблице чисел на проход, а потом забирает ответ. Больше копий нет, и это видно в
//! учёте [`gpu::Gpu::transfers`]: следующий проход читает то самое место, в которое писал прошлый.
use super::{
    places::{Places, Room, straight_out},
    slots::{Owner, Sent, SlotNumber, Slots},
    workshop::{Card, PreparedGraph},
};
use gpu::{Computation, Dispatch, Gpu, HostAccess, Lane, Readiness};
use sound::{
    Block, Cursor, Orders, PlayedScore, Source, TimedStep, Timing, input_cursor,
    shader::{Binding, NodeNumbers, write_carrying},
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use trace::FrameTrace;

/// Чем кончилось ожидание блока.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Ответ лежит у вызывающего.
    Taken,
    /// Срок вышел. Блок ещё у видеокарты, и место его занято.
    Late,
}

pub(super) struct CardLine {
    graph: PreparedGraph,
    /// Через неё пишут, отправляют и ждут: она знает, ради какого куска звука.
    gpu: Gpu,
    timing: Timing,
    places: Places,
    slots: Slots,
    /// Задания узлов в порядке счёта. Место хранится между блоками.
    orders: Vec<Orders>,
    /// Таблица, которую пишут сейчас.
    words: Vec<u32>,
    longest_block: u32,
    /// Полоса видеокарты: звук идёт своей, а проба чужого узла — фоновой.
    lane: Lane,
    /// В кольцах лежит чужой звук: следующий блок сначала очистит их.
    is_dirty: bool,
    /// Лишняя копия между проходами: ею проверяют, что учёт её замечает.
    #[cfg(test)]
    pub(super) wastes_a_copy: bool,
}

impl CardLine {
    /// Занимает всю память сразу: дальше ни один блок её не просит.
    pub(super) fn new(
        graph: &PreparedGraph,
        card: &Card,
        timing: Timing,
        channels: u16,
        lane: Lane,
    ) -> gpu::Result<Self> {
        let settings = graph.settings();
        let longest_block = settings.longest_block().min(timing.longest_block);
        let slots = settings.slots();
        let room = Room {
            graph: graph.checked(),
            timing: &timing,
            channels,
            longest_block,
            slots,
        };
        let places = Places::new(card, room)?;
        let tables = card.passes.iter();
        let tables = tables.map(|pass| pass.shader.table.words(longest_block));
        Ok(Self {
            words: vec![0; tables.max().unwrap_or(0).max(sound::shader::CARRYING_WORDS)],
            orders: vec![Orders::default(); graph.checked().steps().len()],
            slots: Slots::new(slots),
            places,
            timing,
            longest_block,
            is_dirty: true,
            lane,
            graph: graph.clone(),
            gpu: card.gpu.clone(),
            #[cfg(test)]
            wastes_a_copy: false,
        })
    }

    /// Дальше блоки идут ради этой работы. На сам звук не влияет.
    pub(super) fn work_for(&mut self, work: FrameTrace) {
        if self.gpu.purpose() != work {
            self.gpu = self.gpu.working_for(work);
        }
    }

    /// Номера блока в журнале: внутри какого куска его ждут и какая отправка его считает.
    pub(super) fn trace_of(&self, slot: SlotNumber) -> FrameTrace {
        let submission = match self.slots.owner(slot) {
            Owner::Card(sent) => Some(self.gpu.numbered(sent.mark)),
            Owner::Nobody | Owner::Filler => None,
        };
        FrameTrace {
            submission,
            ..self.gpu.purpose()
        }
    }

    pub(super) fn longest_block(&self) -> u32 {
        self.longest_block
    }

    pub(super) fn timing(&self) -> &Timing {
        &self.timing
    }

    /// Следующий блок сначала очистит память графа. Блоков, которые уже у видеокарты, это не касается: очередь
    /// идёт по порядку.
    pub(super) fn forget_sound(&mut self) {
        self.is_dirty = true;
    }

    /// Следующий блок начнёт с тишины. Блоки, которые уже у видеокарты, доделаются и пропадут.
    pub(super) fn start_over(&mut self) {
        self.forget_sound();
        for slot in 0..self.slots.len() {
            self.slots.give_up(SlotNumber(slot));
        }
    }

    /// Отдаёт блок видеокарте. `None` — свободных мест нет, ничего не отправлено.
    pub(super) fn submit(
        &mut self,
        card: &Card,
        block: &Block,
        score: &PlayedScore,
        entry: &[f32],
        due: Instant,
    ) -> gpu::Result<Option<SlotNumber>> {
        self.slots.reclaim(|mark| card.gpu.is_finished(mark))?;
        // Мест у графа хватает, но полоса одна на все графы: в полную отправка встала бы вместе с потоком звука.
        if self.lane == Lane::Sound && !card.gpu.has_room(self.lane)? {
            return Ok(None);
        }
        let Some(slot) = self.slots.claim() else {
            return Ok(None);
        };
        let sent = self.fill(card, slot, block, score, entry);
        match sent {
            Ok(mark) => {
                self.is_dirty = false;
                let is_stale = false;
                self.slots.send(
                    slot,
                    Sent {
                        block: *block,
                        due,
                        mark,
                        is_stale,
                    },
                );
                Ok(Some(slot))
            }
            Err(error) => {
                self.slots.free(slot);
                Err(error)
            }
        }
    }

    fn fill(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        block: &Block,
        score: &PlayedScore,
        entry: &[f32],
    ) -> gpu::Result<gpu::Submission> {
        let place = self.places.slots[slot.0].entry.clone();
        if self.graph.checked().hears_entry() {
            self.write(card, place, bytemuck::cast_slice(entry))?;
        }
        let mut work = match self.lane {
            Lane::Sound => self.gpu.sound_computation()?,
            Lane::Picture | Lane::Background => self.gpu.computation()?,
        };
        if self.is_dirty {
            work.clear(&self.places.store);
        }
        self.carry_in(card, slot, block, &mut work)?;
        for pass in 0..card.passes.len() {
            self.pass(card, (slot, pass), block, score, &mut work)?;
        }
        self.carry_out(card, slot, block, &mut work)?;
        work.submit()
    }

    fn write(&self, card: &Card, place: Range<u64>, bytes: &[u8]) -> gpu::Result<()> {
        // Дальше лежат числа соседнего прохода: лишнее слово испортило бы их молча.
        if bytes.len() as u64 > place.end - place.start {
            return Err(refused("кусок блока длиннее своего места"));
        }
        match self.places.input.write(&card.gpu, place.start, bytes)? {
            HostAccess::Done => Ok(()),
            // Свободное место видеокарта не трогает: иначе кольцо мест ведёт счёт неверно.
            HostAccess::Busy => Err(refused("место блока ещё занято")),
        }
    }

    /// Один проход: таблица чисел и вызов шейдера.
    fn pass(
        &mut self,
        card: &Card,
        (slot, number): (SlotNumber, usize),
        block: &Block,
        score: &PlayedScore,
        work: &mut Computation,
    ) -> gpu::Result<()> {
        let pass = &card.passes[number];
        let checked = self.graph.checked();
        let nodes = &pass.shader.nodes;
        let mut cursors = Vec::with_capacity(nodes.len());
        for place in nodes {
            let (step, timing) = (&checked.steps()[*place], &self.timing.steps[*place]);
            let node = TimedStep {
                place: *place,
                step,
                timing,
            };
            self.orders[*place].collect(node, block, score);
            let inputs = step.wires.iter().enumerate().map(|(index, wire)| {
                wire.map_or(Cursor::default(), |wire| match wire.source {
                    // Вход без кольца лежит в месте блока с самого начала.
                    Source::Entry if self.places.entry_ring.is_none() => Cursor {
                        place: 0,
                        length: block.frames,
                    },
                    source => {
                        let length = self.places.heard_length(source, block.frames);
                        input_cursor(block, timing, index, length)
                    }
                })
            });
            let memories = self.places.memory_lengths(*place);
            let memories = memories.map(|length| Cursor::of_frame(block.first_frame, length));
            cursors.push((
                inputs.collect::<Vec<Cursor>>(),
                memories.collect::<Vec<Cursor>>(),
            ));
        }
        let numbers: Vec<NodeNumbers<'_>> = nodes
            .iter()
            .zip(&cursors)
            .map(|(place, (inputs, memories))| NodeNumbers {
                orders: &self.orders[*place],
                inputs,
                memories,
            })
            .collect();
        let root = nodes.last().copied().unwrap_or_default();
        let told = self.places.told(root, block);
        let table = &pass.shader.table;
        let used = table.write(&mut self.words, told, &numbers);
        let used = used.map_err(refused)?;
        let place = self.places.slots[slot.0].tables[number].clone();
        self.write(card, place, bytemuck::cast_slice(&self.words[..used]))?;
        let bound = pass.shader.bindings.iter();
        let bound: Vec<&gpu::Buffer> = bound
            .map(|binding| self.places.bound(*binding, root, number, slot.0))
            .collect();
        let channels = block.layout.channels() as u32;
        let span = work.begin_span(&pass.shader.label);
        work.dispatch(&Dispatch {
            pipeline: &pass.pipeline,
            textures: &[],
            buffers: &bound,
            parameters: &[],
            groups: pass.shader.groups(block.frames, channels),
        })?;
        work.end_span(span);
        #[cfg(test)]
        if self.wastes_a_copy {
            self.waste(root, slot, work)?;
        }
        Ok(())
    }

    /// Перекладывает ответ прохода туда и обратно: звук не меняется, а копия есть.
    #[cfg(test)]
    fn waste(&self, root: usize, slot: SlotNumber, work: &mut Computation) -> gpu::Result<()> {
        let from = self.places.bound(Binding::Told, root, 0, slot.0);
        let spare = work
            .gpu()
            .create_storage(gpu::Purpose::Sound, from.size())?;
        let start = |buffer| gpu::Slice { buffer, offset: 0 };
        work.copy(start(from), start(&spare), from.size())?;
        work.copy(start(&spare), start(from), from.size())
    }

    /// Кладёт вход в кольцо, если его читают с задержкой.
    fn carry_in(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        block: &Block,
        work: &mut Computation,
    ) -> gpu::Result<()> {
        let Some(ring) = &self.places.entry_ring else {
            return Ok(());
        };
        let from = Cursor {
            place: 0,
            length: block.frames,
        };
        let told = sound::shader::Told {
            cursor: Cursor::of_frame(block.first_frame, ring.length),
            strides: [block.layout.channels(), 1],
        };
        write_carrying(&mut self.words, block, from, told);
        let table = card.passes.len();
        let ring = ring.buffer.clone();
        let source = self.places.parts(slot.0).entry.clone();
        self.carry(card, (slot, table), block, [&source, &ring], work)
    }

    /// Отдаёт процессору ответ, который остался в кольце, потому что граф слышит его и сам.
    fn carry_out(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        block: &Block,
        work: &mut Computation,
    ) -> gpu::Result<()> {
        let Some(ring) = self.places.exit_ring() else {
            return Ok(());
        };
        let from = Cursor::of_frame(block.first_frame, ring.length);
        write_carrying(&mut self.words, block, from, straight_out(block));
        let table = card.passes.len() + 1;
        let ring = ring.buffer.clone();
        let target = self.places.parts(slot.0).told.clone();
        self.carry(card, (slot, table), block, [&ring, &target], work)
    }

    fn carry(
        &self,
        card: &Card,
        (slot, table): (SlotNumber, usize),
        block: &Block,
        [from, to]: [&gpu::Buffer; 2],
        work: &mut Computation,
    ) -> gpu::Result<()> {
        let words = &self.words[..sound::shader::CARRYING_WORDS];
        let place = self.places.slots[slot.0].tables[table].clone();
        self.write(card, place, bytemuck::cast_slice(words))?;
        let table = &self.places.parts(slot.0).tables[table];
        work.dispatch(&Dispatch {
            pipeline: &card.carrier,
            textures: &[],
            buffers: &[table, from, to],
            parameters: &[],
            groups: [
                block.frames.div_ceil(sound::shader::FRAMES_AT_ONCE),
                block.layout.channels() as u32,
                1,
            ],
        })
    }

    /// Забирает ответ блока, если он готов к сроку. Не ждёт ни дольше срока, ни дольше `longest_wait`. `told`
    /// получает отсчёты в раскладке блока.
    pub(super) fn take(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        longest_wait: Duration,
        told: &mut Vec<f32>,
    ) -> gpu::Result<Answer> {
        let Owner::Card(sent) = self.slots.owner(slot) else {
            return Ok(Answer::Late);
        };
        let left = sent.due.saturating_duration_since(Instant::now());
        if self.gpu.wait_for(sent.mark, left.min(longest_wait))? == Readiness::Late {
            return Ok(Answer::Late);
        }
        told.resize(sent.block.samples(), 0.0);
        self.read(card, slot, 0, told)?;
        self.slots.free(slot);
        Ok(Answer::Taken)
    }

    /// Последний отсчёт блока, который опоздал, но уже готов. Место после этого свободно.
    pub(super) fn last_frame_of(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        frame: &mut [f32],
    ) -> gpu::Result<bool> {
        let Owner::Card(sent) = self.slots.owner(slot) else {
            return Ok(false);
        };
        if !card.gpu.is_finished(sent.mark)? {
            return Ok(false);
        }
        self.read(card, slot, sent.block.samples() - frame.len(), frame)?;
        self.slots.free(slot);
        Ok(true)
    }

    fn read(
        &self,
        card: &Card,
        slot: SlotNumber,
        from: usize,
        told: &mut [f32],
    ) -> gpu::Result<()> {
        let start = self.places.slots[slot.0].told.start + (from * size_of::<f32>()) as u64;
        let bytes = bytemuck::cast_slice_mut(told);
        match self.places.output.read_into(&card.gpu, start, bytes)? {
            HostAccess::Done => Ok(()),
            HostAccess::Busy => Err(refused("готовый блок ещё занят")),
        }
    }

    /// Блок никому не нужен.
    pub(super) fn give_up(&mut self, slot: SlotNumber) {
        self.slots.give_up(slot);
    }

    /// Ждёт, пока видеокарта освободит хоть одно место у графа и в самой полосе. Только для файла и прогрева до пуска.
    pub(super) fn wait_for_a_slot(&mut self, patience: Duration) -> gpu::Result<bool> {
        let deadline = Instant::now() + patience;
        if let Some(oldest) = self.slots.oldest()
            && self.gpu.wait_for(oldest.mark, patience)? == Readiness::Late
        {
            return Ok(false);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        Ok(self.gpu.wait_for_room(self.lane, left)? == Readiness::Ready)
    }

    /// Какой проход какие места читает и пишет: по этому видно, что между проходами звук никуда не едет.
    pub(super) fn route(&self, card: &Card) -> Vec<PassRoute> {
        let store_of = |binding: Binding, root: usize| -> Option<(Store, Range<u64>)> {
            let slot = &self.places.slots[0];
            let ring = |kept: &super::places::Kept| (Store::VideoMemory, kept.bytes.clone());
            match binding {
                Binding::Table => None,
                Binding::Heard(Source::Entry) => Some(match &self.places.entry_ring {
                    Some(kept) => ring(kept),
                    None => (Store::HostInput, slot.entry.clone()),
                }),
                Binding::Heard(Source::Step(place)) => Some(self.places.home_of(place)),
                Binding::Told => Some(self.places.home_of(root)),
                Binding::Kept { step, memory } => {
                    Some(ring(&self.places.memory(step, memory).clone()))
                }
            }
        };
        let passes = card.passes.iter().map(|pass| {
            let root = pass.shader.nodes.last().copied().unwrap_or_default();
            let mut route = PassRoute {
                label: pass.shader.label.clone(),
                hears: Vec::new(),
                tells: Vec::new(),
                keeps: Vec::new(),
            };
            for binding in &pass.shader.bindings {
                let Some((store, bytes)) = store_of(*binding, root) else {
                    continue;
                };
                let place = SoundPlace { store, bytes };
                match binding {
                    Binding::Table => {}
                    Binding::Heard(_) => route.hears.push(place),
                    Binding::Told => route.tells.push(place),
                    Binding::Kept { .. } => route.keeps.push(place),
                }
            }
            route
        });
        passes.collect()
    }
}

/// Блок не ушёл видеокарте или не вернулся, потому что счёт мест разошёлся: продолжать на нём нельзя.
fn refused(reason: impl ToString) -> gpu::GpuError {
    gpu::GpuError::Failed {
        stage: "звук",
        reason: reason.to_string(),
    }
}

/// Буфер, в котором лежит звук.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Store {
    /// Память, куда процессор кладёт вход: шейдер читает её на месте.
    HostInput,
    /// Общий буфер видеопамяти: кольца и память узлов.
    VideoMemory,
    /// Память, куда шейдер пишет ответ, а процессор читает его на месте.
    HostOutput,
}

/// Диапазон байтов в одном из буферов.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundPlace {
    pub store: Store,
    pub bytes: Range<u64>,
}

/// Что читает и пишет один проход.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassRoute {
    /// Имена узлов прохода.
    pub label: String,
    pub hears: Vec<SoundPlace>,
    pub tells: Vec<SoundPlace>,
    /// Память узлов: её проход и читает, и пишет.
    pub keeps: Vec<SoundPlace>,
}
