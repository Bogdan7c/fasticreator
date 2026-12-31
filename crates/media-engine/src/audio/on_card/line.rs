//! Конвейер видеокарты: блок заходит входом и таблицей чисел, проходы передают его друг другу прямо в
//! видеопамяти, а последний пишет ответ в память, которую читает процессор.
//!
//! Процессор кладёт вход и по таблице чисел на проход, а потом забирает ответ. Больше копий нет, и это видно в
//! учёте [`gpu::Gpu::transfers`]: следующий проход читает то самое место, в которое писал прошлый.
use super::{
    convoy::{Convoy, Haste, Patience, Shipper, Voyage},
    places::{Places, Room, straight_out},
    slots::{Memory, Sent, SlotNumber, Slots},
    snapshots::Delivery,
    workshop::{Card, PreparedGraph},
};
use gpu::{Dispatch, Draft, Gpu, HostAccess, Readiness};
use sound::{
    Block, Cursor, Orders, PlayedScore, Source, TimedStep, Timing, input_cursor,
    shader::{Binding, NodeNumbers, write_carrying},
};
use std::{ops::Range, rc::Rc, time::Duration};
use trace::FrameTrace;

/// Чем кончилось ожидание блока.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// Ответ лежит у вызывающего.
    Taken,
    /// Срок вышел. Блок ещё у видеокарты, и место его занято.
    Late,
}

/// Блок, который отдают видеокарте.
#[derive(Clone, Copy)]
pub(super) struct Cargo<'a> {
    pub(super) block: &'a Block,
    pub(super) score: &'a PlayedScore,
    pub(super) entry: &'a [f32],
    /// Сколько ждать ответа с отправки.
    pub(super) patience: Duration,
    pub(super) haste: Haste,
    /// Куда снять состояние графа перед блоком.
    pub(super) snapshot: Option<&'a gpu::Buffer>,
}

pub(super) struct CardLine {
    graph: PreparedGraph,
    /// Через неё пишут, грузят и ждут: она знает, ради какого куска звука.
    gpu: Gpu,
    /// Под этим именем блоки графа едут в общей отправке.
    shipper: Shipper,
    timing: Timing,
    places: Places,
    slots: Slots,
    /// Задания узлов в порядке счёта. Место хранится между блоками.
    orders: Vec<Orders>,
    /// Таблица, которую пишут сейчас.
    words: Vec<u32>,
    longest_block: u32,
    /// В кольцах лежит чужой звук: следующий блок сначала очистит их.
    /// С чего начнётся память перед следующим блоком. `None` — с того, на чём кончил прошлый.
    opening: Option<Memory>,
    /// Лишняя копия между проходами: ею проверяют, что учёт её замечает.
    #[cfg(test)]
    pub(super) wastes_a_copy: bool,
    /// Следующий блок откажет на последнем проходе, когда остальные уже в черновике.
    #[cfg(test)]
    pub(super) refuses_next_block: bool,
}

impl CardLine {
    /// Занимает всю память сразу: дальше ни один блок её не просит.
    pub(super) fn new(
        graph: &PreparedGraph,
        card: &Card,
        timing: Timing,
        channels: u16,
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
            opening: Some(Memory::Silence),
            shipper: Shipper::default(),
            graph: graph.clone(),
            gpu: card.gpu.clone(),
            #[cfg(test)]
            wastes_a_copy: false,
            #[cfg(test)]
            refuses_next_block: false,
        })
    }

    /// Дальше блоки идут ради этой работы. На сам звук не влияет.
    pub(super) fn work_for(&mut self, work: FrameTrace) {
        if self.gpu.purpose() != work {
            self.gpu = self.gpu.working_for(work);
        }
    }

    /// Есть ли место под следующий блок. Места, с которыми видеокарта уже закончила, заодно освобождаются.
    pub(super) fn has_room(&mut self, card: &Card) -> gpu::Result<bool> {
        self.slots.reclaim(|mark| card.gpu.is_finished(mark))?;
        Ok(!self.slots.is_full())
    }

    /// Заняты ли все места.
    pub(super) fn is_full(&self) -> bool {
        self.slots.is_full()
    }

    /// Какой блок занимает это место.
    pub(super) fn block_of(&self, slot: SlotNumber) -> Option<Block> {
        self.slots.sent(slot).map(|sent| sent.block)
    }

    /// Каким рейсом едет блок. Спрашивают до ожидания: забранный блок место уже освободил.
    pub(super) fn voyage_of(&self, slot: SlotNumber) -> Option<Rc<Voyage>> {
        self.slots.sent(slot).map(|sent| sent.voyage.clone())
    }

    /// Снимок, который делают вместе с этим блоком.
    pub(super) fn snapshot_of(&self, slot: SlotNumber) -> Option<Delivery> {
        self.slots.sent(slot)?.snapshot.clone()
    }

    /// Всё, что граф помнит между блоками.
    pub(super) const fn state(&self) -> &gpu::Buffer {
        &self.places.store
    }

    /// Номера блока в журнале: внутри какого куска его ждали и какая отправка его считала. Спрашивают после ожидания:
    /// оно само могло отправить рейс.
    pub(super) fn trace_of(&self, voyage: Option<&Voyage>) -> FrameTrace {
        let departed = voyage.and_then(|voyage| voyage.departed().ok().flatten());
        FrameTrace {
            submission: departed.map(|departed| self.gpu.numbered(departed.mark)),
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
        self.opening = Some(Memory::Silence);
    }

    /// Следующий блок начнёт с `memory`. Блоки, которые уже у видеокарты, доделаются и пропадут, а погруженные не уедут.
    pub(super) fn start_over(&mut self, memory: Memory, convoy: &Convoy) {
        self.opening = Some(memory);
        convoy.unload(&self.shipper);
        self.slots.start_over();
    }

    /// Снимает с рейса всё, что ещё не уехало: состояние графа в видеопамяти останется таким, как до этих блоков. Отвечает,
    /// с какого отсчёта продолжать; `None` — на берегу ничего не было.
    pub(super) fn take_ashore(&mut self, convoy: &Convoy) -> Option<i64> {
        convoy.unload(&self.shipper);
        let unloaded = self.slots.unload();
        let not_opened = unloaded.iter().find_map(|sent| sent.opening.clone());
        self.opening = self.opening.take().or(not_opened);
        let places = unloaded.iter().map(|sent| sent.block.first_frame);
        places.min()
    }

    /// Грузит блок в общую отправку. `None` — свободных мест нет, ничего не погружено. Отказ оставляет блок здесь:
    /// соседние графы едут без него.
    pub(super) fn submit(
        &mut self,
        card: &Card,
        convoy: &Convoy,
        cargo: Cargo<'_>,
    ) -> gpu::Result<Option<SlotNumber>> {
        if !self.has_room(card)? {
            return Ok(None);
        }
        let Some(slot) = self.slots.claim() else {
            return Ok(None);
        };
        let draft = self
            .draft(card, slot, cargo)
            .inspect_err(|_| self.slots.free(slot))?;
        let snapshot = cargo.snapshot.map(|_| Delivery::default());
        let sent = Sent {
            block: *cargo.block,
            patience: cargo.patience,
            voyage: convoy.load(&self.gpu, &self.shipper, cargo.haste, draft),
            is_stale: false,
            opening: self.opening.take(),
            snapshot,
        };
        self.slots.send(slot, sent);
        Ok(Some(slot))
    }

    /// Кладёт вход и таблицы на место блока и собирает его проходы.
    fn draft(&mut self, card: &Card, slot: SlotNumber, cargo: Cargo<'_>) -> gpu::Result<Draft> {
        let Cargo {
            block,
            score,
            entry,
            ..
        } = cargo;
        let place = self.places.slots[slot.0].entry.clone();
        if self.graph.checked().hears_entry() {
            self.write(card, place, bytemuck::cast_slice(entry))?;
        }
        let mut work = Draft::default();
        let store = |buffer| gpu::Slice { buffer, offset: 0 };
        let state = &self.places.store;
        match &self.opening {
            None => {}
            Some(Memory::Silence) => work.clear(state),
            Some(Memory::Snapshot(from)) => work.copy(store(from), store(state), state.size())?,
        }
        if let Some(to) = cargo.snapshot {
            work.copy(store(state), store(to), state.size())?;
        }
        self.carry_in(card, slot, block, &mut work)?;
        for pass in 0..card.passes.len() {
            self.pass(card, (slot, pass), block, score, &mut work)?;
        }
        self.carry_out(card, slot, block, &mut work)?;
        #[cfg(test)]
        if std::mem::take(&mut self.refuses_next_block) {
            return Err(refused("проверка"));
        }
        Ok(work)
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
        work: &mut Draft,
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
        work.dispatch(&Dispatch {
            pipeline: &pass.pipeline,
            textures: &[],
            buffers: &bound,
            parameters: &[],
            groups: pass.shader.groups(block.frames, channels),
        })?;
        #[cfg(test)]
        if self.wastes_a_copy {
            self.waste(card, (root, slot), work)?;
        }
        Ok(())
    }

    /// Перекладывает ответ прохода туда и обратно: звук не меняется, а копия есть.
    #[cfg(test)]
    fn waste(
        &self,
        card: &Card,
        (root, slot): (usize, SlotNumber),
        work: &mut Draft,
    ) -> gpu::Result<()> {
        let from = self.places.bound(Binding::Told, root, 0, slot.0);
        let spare = card.gpu.create_storage(gpu::Purpose::Sound, from.size())?;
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
        work: &mut Draft,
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
        work: &mut Draft,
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
        work: &mut Draft,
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
        convoy: &Convoy,
        slot: SlotNumber,
        longest_wait: Duration,
        told: &mut Vec<f32>,
    ) -> gpu::Result<Answer> {
        let Some(sent) = self.slots.sent(slot) else {
            return Ok(Answer::Late);
        };
        let patience = Patience {
            now: longest_wait,
            since_departure: Some(sent.patience),
        };
        if convoy.wait(&self.gpu, &sent.voyage, patience)? == Readiness::Late {
            return Ok(Answer::Late);
        }
        told.resize(sent.block.samples(), 0.0);
        self.read(card, slot, 0, told)?;
        self.slots.free(slot);
        Ok(Answer::Taken)
    }

    /// Сколько блоков после отсчёта `place` видеокарта уже досчитала. `None` — она об этом не отвечает.
    pub(super) fn ready_after(&self, card: &Card, place: i64) -> Option<usize> {
        let mut ready = 0;
        for voyage in self.slots.voyages_after(place) {
            let departed = voyage.departed().ok()?;
            let is_back = departed.map(|departed| card.gpu.is_finished(departed.mark));
            ready += usize::from(is_back.transpose().ok()?.unwrap_or(false));
        }
        Some(ready)
    }

    /// Ещё ли блок ждёт отправки.
    pub(super) fn is_loading(&self, slot: SlotNumber) -> bool {
        let sent = self.slots.sent(slot);
        sent.is_some_and(|sent| sent.voyage.is_loading())
    }

    /// Последний отсчёт блока, который опоздал, но уже готов. Место после этого свободно.
    pub(super) fn last_frame_of(
        &mut self,
        card: &Card,
        slot: SlotNumber,
        frame: &mut [f32],
    ) -> gpu::Result<bool> {
        let Some(sent) = self.slots.sent(slot) else {
            return Ok(false);
        };
        let samples = sent.block.samples();
        match sent.voyage.departed()? {
            Some(departed) if card.gpu.is_finished(departed.mark)? => {}
            _ => return Ok(false),
        }
        self.read(card, slot, samples - frame.len(), frame)?;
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

    /// Ждёт, пока видеокарта освободит хоть одно место у графа. Только для файла и прогрева до пуска.
    pub(super) fn wait_for_a_slot(
        &mut self,
        convoy: &Convoy,
        patience: Duration,
    ) -> gpu::Result<bool> {
        let Some(oldest) = self.slots.oldest() else {
            return Ok(true);
        };
        let patience = Patience {
            now: patience,
            since_departure: None,
        };
        Ok(convoy.wait(&self.gpu, &oldest, patience)? == Readiness::Ready)
    }

    /// Какой проход какие места читает и пишет: по этому видно, что между проходами звук никуда не едет. Перекладывания на краях графа,
    /// если они здесь есть, стоят первым и последним.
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
                role: PassRole::Counts,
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
        let edge = |role, label: &str, [from, to]: [(Store, Range<u64>); 2]| {
            let place = |(store, bytes)| vec![SoundPlace { store, bytes }];
            PassRoute {
                role,
                label: label.to_owned(),
                hears: place(from),
                tells: place(to),
                keeps: Vec::new(),
            }
        };
        let slot = &self.places.slots[0];
        let ring = |kept: &super::places::Kept| (Store::VideoMemory, kept.bytes.clone());
        let carried_in = self.places.entry_ring.as_ref().map(|kept| {
            let places = [(Store::HostInput, slot.entry.clone()), ring(kept)];
            edge(PassRole::CarriesIn, "carry in", places)
        });
        let carried_out = self.places.exit_ring().map(|kept| {
            let places = [ring(kept), (Store::HostOutput, slot.told.clone())];
            edge(PassRole::CarriesOut, "carry out", places)
        });
        carried_in
            .into_iter()
            .chain(passes)
            .chain(carried_out)
            .collect()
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

/// Зачем проход.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PassRole {
    /// Считает узлы.
    Counts,
    /// Перекладывает вход в кольцо: какому-то узлу нужно его прошлое.
    CarriesIn,
    /// Перекладывает ответ из кольца: его слышит и кто-то внутри графа.
    CarriesOut,
}

/// Что читает и пишет один проход.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassRoute {
    pub role: PassRole,
    /// Имена узлов прохода.
    pub label: String,
    pub hears: Vec<SoundPlace>,
    pub tells: Vec<SoundPlace>,
    /// Память узлов: её проход и читает, и пишет.
    pub keeps: Vec<SoundPlace>,
}
