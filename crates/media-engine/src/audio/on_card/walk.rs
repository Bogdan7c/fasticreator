//! Ход: граф в видеопамяти, который идёт по звуку со своего места. Назад он не сбрасывается: опоздал — продолжит с того же
//! отсчёта, потому что пройденное состояние верно.
use super::{
    convoy::{Convoy, Haste, Patience, Voyage},
    history::History,
    line::{Answer, CardLine, Cargo},
    slots::SlotNumber,
    speed::CardSpeed,
    warmth::Origin,
    workshop::Card,
};
use gpu::Readiness;
use sound::{Block, Onset, PlayedScore};
use std::{rc::Rc, time::Duration};

/// Кусок прогрева, который сейчас у видеокарты или едет к ней. У хода он один: следующий ждёт его возвращения, и чужой
/// кадр успевает между ними.
struct Slice {
    voyage: Rc<Voyage>,
    frames: u32,
}

/// Откуда ход берёт звук.
#[derive(Clone, Copy)]
pub(super) struct Ground<'a> {
    pub(super) score: &'a PlayedScore,
    pub(super) history: &'a History,
    /// Формат и поколение блоков. Место и длина у каждого куска свои.
    pub(super) shape: Block,
    /// Раньше этого отсчёта вход уже забыт.
    pub(super) known_from: i64,
    /// Откуда начать заново, чтобы к этому отсчёту звучать точно, насколько позволяет память.
    pub(super) origin_before: &'a dyn Fn(i64) -> Origin,
}

pub(super) struct Walk {
    pub(super) line: CardLine,
    /// Отсчёт, который ход получит следующим.
    next: i64,
    /// С этого отсчёта его звук не отличить от сплошной игры.
    exact_from: i64,
    /// Плавное начало: им начинается звук, взятый с середины.
    onset: Onset,
    slice: Option<Slice>,
    /// Блок прямо перед тем, который сейчас заберут, если самого его не услышали: он опоздал или был прогревом. По
    /// его концу сошьётся стык.
    overdue: Option<SlotNumber>,
    /// Чем кончился последний отданный блок и где. По нему тоже сшивают стык.
    last: Vec<f32>,
    last_end: Option<i64>,
    /// Номер начала: по нему один и тот же ход до перезапуска и после не спутать.
    serial: u32,
    entry: Vec<f32>,
}

impl Walk {
    pub(super) fn new(line: CardLine) -> Self {
        Self {
            line,
            next: 0,
            exact_from: 0,
            onset: Onset::default(),
            slice: None,
            overdue: None,
            last: Vec::new(),
            last_end: None,
            serial: 0,
            entry: Vec::new(),
        }
    }

    /// Начинает с чистой памятью. `serial` у каждого начала свой.
    pub(super) fn start(&mut self, origin: Origin, serial: u32, convoy: &Convoy) {
        self.line.start_over(convoy);
        self.slice = None;
        self.overdue = None;
        self.last_end = None;
        self.next = origin.from;
        self.exact_from = origin.exact_from;
        self.onset = origin.onset;
        self.serial = serial;
    }

    /// Блоки опоздали, так и не уехав. Дальше они поедут прогревом: крупнее и отдельно от звука соседей.
    pub(super) fn take_ashore(&mut self, convoy: &Convoy) {
        if let Some(first) = self.line.take_ashore(convoy) {
            self.next = first;
            self.slice = None;
            self.overdue = None;
        }
    }

    pub(super) const fn serial(&self) -> u32 {
        self.serial
    }

    /// Граф спал до отсчёта `until`: в памяти снова тишина, и она верна. Блоки в пути от этого не страдают.
    pub(super) fn sleep(&mut self, until: i64) {
        self.line.forget_sound();
        self.next = until;
        self.exact_from = until;
        self.onset = Onset::default();
    }

    pub(super) const fn next(&self) -> i64 {
        self.next
    }

    pub(super) const fn exact_from(&self) -> i64 {
        self.exact_from
    }

    /// Везёт ли кто-нибудь кусок прогрева. По вернувшемуся судят о скорости: `usual` — сколько куску отведено.
    pub(super) fn is_carrying(
        &mut self,
        card: &Card,
        speed: &CardSpeed,
        usual: Duration,
    ) -> gpu::Result<bool> {
        let Some(slice) = &self.slice else {
            return Ok(false);
        };
        match slice.voyage.departed()? {
            Some(departed) if card.gpu.is_finished(departed.mark)? => {
                let within = departed.at.elapsed() / slice.voyage.crew();
                speed.returned_early(slice.frames, within, usual);
                self.slice = None;
                Ok(false)
            }
            Some(_) | None => Ok(true),
        }
    }

    /// Не вернулся ли ещё кусок прогрева, о котором знали в прошлый раз.
    pub(super) const fn is_catching_up(&self) -> bool {
        self.slice.is_some()
    }

    /// Ждёт ли кусок прогрева общей отправки.
    pub(super) fn is_slice_ashore(&self) -> bool {
        let slice = self.slice.as_ref();
        slice.is_some_and(|slice| slice.voyage.is_loading())
    }

    /// Грузит кусок прогрева до отсчёта `until`, но не больше `room` отсчётов. Отвечает, сколько погрузил: мест может и
    /// не быть.
    pub(super) fn catch_up(
        &mut self,
        card: &Card,
        until: i64,
        room: u32,
        ground: Ground<'_>,
        convoy: &Convoy,
    ) -> gpu::Result<u32> {
        let began = self.next;
        let until = until.min(began + i64::from(room));
        let mut last = None;
        while self.next < until {
            let left = u32::try_from(until - self.next).unwrap_or(u32::MAX);
            let frames = left.min(self.line.longest_block());
            let part = Block {
                first_frame: self.next,
                frames: ground
                    .score
                    .fitting_block(self.line.timing(), self.next, frames),
                ..ground.shape
            };
            // Ответа никто не ждёт: блок нужен ради состояния.
            let slot = self.load(
                card,
                &part,
                ground,
                (Duration::ZERO, Haste::CatchingUp),
                convoy,
            )?;
            let Some(slot) = slot else {
                break;
            };
            self.set_overdue(slot);
            last = Some(slot);
        }
        let frames = u32::try_from(self.next - began).unwrap_or(u32::MAX);
        if let Some(voyage) = last.and_then(|slot| self.line.voyage_of(slot)) {
            self.slice = Some(Slice { voyage, frames });
        }
        Ok(frames)
    }

    /// Ждёт кусок прогрева и по нему узнаёт скорость видеокарты.
    pub(super) fn wait_for_slice(
        &mut self,
        card: &Card,
        convoy: &Convoy,
        patience: Duration,
        speed: &CardSpeed,
    ) -> gpu::Result<Readiness> {
        let Some(slice) = &self.slice else {
            return Ok(Readiness::Ready);
        };
        let patience = Patience {
            now: patience,
            since_departure: None,
        };
        let was_back = match slice.voyage.departed()? {
            Some(departed) => card.gpu.is_finished(departed.mark)?,
            None => false,
        };
        if convoy.wait(&card.gpu, &slice.voyage, patience)? == Readiness::Late {
            if let Some(departed) = slice.voyage.departed()? {
                // Точного времени ещё нет, но быстрее карта уже не окажется: второй раз этого куска не ждут.
                speed.learn(slice.frames, departed.at.elapsed() / slice.voyage.crew());
            }
            return Ok(Readiness::Late);
        }
        // Вернулся раньше, чем за ним пришли: когда именно, уже не узнать.
        if let (false, Some(departed)) = (was_back, slice.voyage.departed()?) {
            speed.learn(slice.frames, departed.at.elapsed() / slice.voyage.crew());
        }
        self.slice = None;
        Ok(Readiness::Ready)
    }

    /// Отдаёт ходу следующий блок, ответ на который нужен. `None` — мест нет.
    pub(super) fn give(
        &mut self,
        card: &Card,
        block: &Block,
        ground: Ground<'_>,
        (patience, haste): (Duration, Haste),
        convoy: &Convoy,
    ) -> gpu::Result<Option<SlotNumber>> {
        self.load(card, block, ground, (patience, haste), convoy)
    }

    fn load(
        &mut self,
        card: &Card,
        block: &Block,
        ground: Ground<'_>,
        (patience, haste): (Duration, Haste),
        convoy: &Convoy,
    ) -> gpu::Result<Option<SlotNumber>> {
        let mut entry = std::mem::take(&mut self.entry);
        ground.history.read(block.places(), &mut entry);
        let block = &Block {
            onset: self.onset,
            ..*block
        };
        raise(&mut entry, block);
        let cargo = Cargo {
            block,
            score: ground.score,
            entry: &entry,
            patience,
            haste,
        };
        let sent = self.line.submit(card, convoy, cargo);
        self.entry = entry;
        let sent = sent?;
        if sent.is_some() {
            self.next = block.end();
        }
        Ok(sent)
    }

    pub(super) fn set_overdue(&mut self, slot: SlotNumber) {
        if let Some(older) = self.overdue.replace(slot) {
            self.line.give_up(older);
        }
    }

    /// Забирает блок. В `before` ложится отсчёт этого же хода прямо перед блоком, если он известен: бывает, что прошлого
    /// блока не услышали, но он уже доделан.
    pub(super) fn take(
        &mut self,
        card: &Card,
        convoy: &Convoy,
        slot: SlotNumber,
        patience: Duration,
        (told, before): (&mut Vec<f32>, &mut Vec<f32>),
    ) -> gpu::Result<Answer> {
        let block = self.line.block_of(slot);
        let answer = self.line.take(card, convoy, slot, patience, told)?;
        let (Answer::Taken, Some(block)) = (answer, block) else {
            self.set_overdue(slot);
            return Ok(Answer::Late);
        };
        let is_known = self
            .overdue
            .take()
            .is_some_and(|late| matches!(self.line.last_frame_of(card, late, before), Ok(true)));
        if !is_known {
            before.clear();
            if self.last_end == Some(block.first_frame) {
                before.extend_from_slice(&self.last);
            }
        }
        self.last.clear();
        let channels = block.layout.channels();
        self.last.extend_from_slice(&told[told.len() - channels..]);
        self.last_end = Some(block.end());
        Ok(Answer::Taken)
    }
}

/// Плавно начинает вход, взятый с середины.
pub(super) fn raise(entry: &mut [f32], block: &Block) {
    let ends = block.onset.at + i64::from(block.onset.frames);
    if block.first_frame >= ends {
        return;
    }
    let moments = entry.chunks_exact_mut(block.layout.channels());
    for (frame, samples) in block.places().zip(moments) {
        let share = block.onset.share(frame);
        samples.iter_mut().for_each(|sample| *sample *= share);
    }
}
