//! Видеокарта глазами графа: какой ход ведёт звук, какой его догоняет и можно ли отдать блок прямо сейчас.
//!
//! Верное состояние графа — это весь его прогрев, а у долгого эха он длиннее, чем человек готов ждать. Поэтому ходов бывает
//! два. Точный идёт от самого начала прогрева кусками и никогда не начинает заново: опоздал — продолжит. Если к сроку он
//! не успевает, звук ведёт короткий: он начал позже, и в нём ещё нет хвостов того, что звучало раньше. Догнал точный —
//! ходы плавно сменяются.
use super::{
    allowance::{Need, Stage},
    convoy::{Convoy, Haste},
    failure::GraphFailure,
    line::{Answer, CardLine, Cargo},
    listener::Listener,
    slots::{Memory, SlotNumber},
    speed::CardSpeed,
    walk::{Ground, Walk},
    warmth::Origin,
    workshop::PreparedGraph,
};
use sound::{Block, PlayedScore, Timing};
use std::time::{Duration, Instant};
use trace::FrameTrace;

mod leading;
pub(super) use leading::{Given, Heard, Outlook, Wanted};

/// Кому достался блок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sending {
    /// Живой блок ждёт, пока до него дойдёт ведущий ход.
    Waiting,
    /// Видеокарте: он уже у неё или едет к ней общей отправкой.
    Card(Given),
    /// Видеокарта его не получила или ответ не нужен.
    Nowhere,
}

/// Место хода в списке.
type WalkNumber = usize;

/// Ходы сменяются: до отсчёта `until` звучат оба.
#[derive(Clone, Copy, Debug)]
struct Handover {
    from: WalkNumber,
    begins: i64,
    until: i64,
}

/// Погоня точного хода за звуком.
#[derive(Clone, Copy, Debug)]
struct Chase {
    walk: WalkNumber,
    /// На сколько отсчётов он отставал, когда погоня началась.
    gap: i64,
    /// Сколько кусков с тех пор прошёл.
    slices: u32,
}

pub(super) struct CardSide {
    graph: PreparedGraph,
    timing: Timing,
    channels: u16,
    /// Второй ход занимает память, только когда понадобится.
    walks: Vec<Walk>,
    leader: WalkNumber,
    chase: Option<Chase>,
    handover: Option<Handover>,
    /// До этого мига видеокарту не зовут: блок пропущен, и ей дают разобраться с очередью.
    rests_until: Option<Instant>,
    /// Блок пропущен, и видеокарта ещё не вернулась. Вернулась она, когда её блок услышали: отправить — ещё не значит
    /// успеть, после простоя карта просыпается десятки миллисекунд.
    is_returning: bool,
    speed: CardSpeed,
    /// Сколько раз ходы начинались: отсюда их номера.
    starts: u32,
    /// Почему видеокарту больше не зовут.
    failure: Option<GraphFailure>,
}

impl CardSide {
    /// `None` — граф готовили без видеокарты.
    pub(super) fn open(
        graph: &PreparedGraph,
        timing: &Timing,
        channels: u16,
    ) -> Option<Result<Self, GraphFailure>> {
        let card = graph.card()?;
        let line = CardLine::new(graph, card, timing.clone(), channels);
        Some(line.map_err(GraphFailure::from).map(|line| Self {
            graph: graph.clone(),
            timing: timing.clone(),
            channels,
            walks: vec![Walk::new(line)],
            leader: 0,
            chase: None,
            handover: None,
            rests_until: None,
            is_returning: false,
            speed: CardSpeed::default(),
            starts: 0,
            failure: None,
        }))
    }

    pub(super) fn work_for(&mut self, work: FrameTrace) {
        for walk in &mut self.walks {
            walk.line.work_for(work);
        }
    }

    /// Новое звучание: в памяти графа тишина, и начинается она там, где велит `origin`. Отставшая видеокарта начинает
    /// вместе со всеми, и сломавшийся узел тоже: вчерашнего не-числа в памяти уже нет. Потерянное устройство само не
    /// вернётся.
    pub(super) fn start_over(&mut self, origin: Origin, convoy: &Convoy) {
        self.note_recall(&origin);
        for walk in &mut self.walks {
            self.starts = self.starts.wrapping_add(1);
            walk.start(origin.clone(), self.starts, convoy);
        }
        self.leader = 0;
        self.chase = None;
        self.handover = None;
        self.rests_until = None;
        self.is_returning = false;
        if self.is_node_broken() {
            self.failure = None;
            self.graph.meter().card_returned();
        }
    }

    fn note_recall(&self, origin: &Origin) {
        if matches!(origin.memory, Memory::Snapshot(_)) {
            self.graph.meter().snapshot_recalled();
        }
    }

    /// Сколько байтов занимает состояние графа.
    pub(super) fn state_bytes(&self) -> u64 {
        self.walks[self.leader].line.state().size()
    }

    /// Видеокарту не зовут из-за узла: сама она в порядке.
    pub(super) const fn is_node_broken(&self) -> bool {
        matches!(self.failure, Some(GraphFailure::Node(_)))
    }

    /// С какой скоростью видеокарта проходит этот граф.
    pub(super) const fn speed(&self) -> &CardSpeed {
        &self.speed
    }

    /// Граф спал до отсчёта `until`: в его памяти снова тишина, и догонять больше нечего.
    pub(super) fn sleep(&mut self, until: i64) {
        self.chase = None;
        self.handover = None;
        self.walks[self.leader].sleep(until);
    }

    /// Больше не зовёт видеокарту в этом звучании: устройство потеряно или узел сломан.
    pub(super) fn give_up_for_good(&mut self, failure: GraphFailure) {
        if self.failure.is_none() {
            self.failure = Some(failure);
            self.graph.meter().card_failed();
        }
    }

    /// Причина, по которой видеокарту не зовут. `None` — она в строю или скоро вернётся.
    pub(super) const fn failure(&self) -> Option<&GraphFailure> {
        self.failure.as_ref()
    }

    /// Грузит блок файла: ждёт места, сколько понадобится, а сбой не прячет.
    pub(super) fn send_for_file(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        entry: &[f32],
        convoy: &Convoy,
    ) -> Result<Sending, GraphFailure> {
        let graph = self.graph.clone();
        let patience = graph.settings().file.patience;
        let Some(card) = graph.card() else {
            return Ok(Sending::Nowhere);
        };
        let cargo = Cargo {
            block,
            score,
            entry,
            patience,
            haste: Haste::Sounding,
            snapshot: None,
        };
        let line = &mut self.walks[self.leader].line;
        loop {
            if let Some(slot) = line.submit(card, convoy, cargo)? {
                return Ok(Sending::Card(Given::alone(self.leader, slot)));
            }
            if !line.wait_for_a_slot(convoy, patience)? {
                return Err(GraphFailure::FileLate);
            }
        }
    }

    pub(super) fn take_for_file(
        &mut self,
        block: &Block,
        sending: Sending,
        convoy: &Convoy,
        told: &mut Vec<f32>,
    ) -> Result<(), GraphFailure> {
        let graph = self.graph.clone();
        let (Some(card), Sending::Card(given)) = (graph.card(), sending) else {
            return Err(GraphFailure::FileLate);
        };
        let line = &mut self.walks[given.walk].line;
        let voyage = line.voyage_of(given.slot);
        let began = Instant::now();
        let patience = graph.settings().file.patience;
        let answer = line.take(card, convoy, given.slot, patience, told)?;
        let waited = began.elapsed();
        graph.meter().waited(waited);
        let trace = line.trace_of(voyage.as_deref());
        match answer {
            Answer::Taken => {
                let ready = || line.ready_after(card, block.first_frame);
                graph.meter().card_answered(block, trace, waited, ready);
                Ok(())
            }
            Answer::Late => Err(GraphFailure::FileLate),
        }
    }

    /// Следующий блок не запишется: так отказывает испорченная таблица чисел.
    #[cfg(test)]
    pub(super) fn refuse_next_block(&mut self) {
        self.walks[self.leader].line.refuses_next_block = true;
    }
}
