//! Видеокарта глазами графа: в каком она состоянии и можно ли отдать ей блок прямо сейчас.
use super::{
    allowance::{Allowance, Stage},
    failure::GraphFailure,
    history::History,
    line::{Answer, CardLine},
    slots::SlotNumber,
    workshop::PreparedGraph,
};
use gpu::Lane;
use sound::{Block, PlayedScore, Timing};
use std::time::{Duration, Instant};

/// Куда ушёл блок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sending {
    Card(SlotNumber),
    /// Видеокарта его не получила.
    Nowhere,
}

impl Sending {
    pub(super) const fn is_sent(self) -> bool {
        matches!(self, Self::Card(_))
    }
}

/// Верно ли состояние графа в видеопамяти.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Working,
    /// Блок пропущен, и состояние отстало. Звать видеокарту снова не раньше этого мига.
    Behind {
        until: Instant,
    },
    /// Видеокарта догоняет: следующим ей отдадут отсчёт `next`.
    CatchingUp {
        next: i64,
    },
    /// Устройство потеряно или узел сломан.
    Gone,
}

pub(super) struct CardSide {
    graph: PreparedGraph,
    line: CardLine,
    state: State,
    /// Почему видеокарту больше не зовут.
    failure: Option<GraphFailure>,
    /// Сколько ещё можно ждать, если звук живой.
    allowance: Allowance,
    /// Сколько отсчётов входа восстанавливают состояние графа.
    catch_up: u32,
    /// Блок прямо перед тем, который сейчас заберут, если самого его не услышали: он опоздал или был прогревом. По
    /// его концу сошьётся стык.
    overdue: Option<SlotNumber>,
    entry: Vec<f32>,
}

impl CardSide {
    /// `None` — граф готовили без видеокарты.
    pub(super) fn open(
        graph: &PreparedGraph,
        timing: &Timing,
        channels: u16,
        catch_up: u32,
    ) -> Option<Result<Self, GraphFailure>> {
        let card = graph.card()?;
        let line = CardLine::new(graph, card, timing.clone(), channels, Lane::Sound);
        Some(line.map_err(GraphFailure::from).map(|line| Self {
            graph: graph.clone(),
            line,
            state: State::Working,
            failure: None,
            allowance: Allowance::new(graph.settings().live),
            catch_up,
            overdue: None,
            entry: Vec::new(),
        }))
    }

    /// Новое звучание: в памяти графа тишина. Отставшая видеокарта начинает вместе со всеми, потерянная — нет.
    pub(super) fn start_over(&mut self) {
        self.line.start_over();
        self.allowance = Allowance::new(self.graph.settings().live);
        self.overdue = None;
        if self.state != State::Gone {
            self.state = State::Working;
        }
    }

    /// В памяти графа снова тишина: он спал.
    pub(super) fn forget_sound(&mut self) {
        self.line.forget_sound();
    }

    /// Больше не зовёт видеокарту: устройство потеряно или узел сломан.
    pub(super) fn give_up_for_good(&mut self, failure: GraphFailure) {
        if self.state != State::Gone {
            self.state = State::Gone;
            self.failure = Some(failure);
            self.graph.meter().card_failed();
        }
    }

    /// Причина, по которой видеокарту больше не зовут. `None` — она в строю или скоро вернётся.
    pub(super) fn failure(&self) -> Option<&GraphFailure> {
        self.failure.as_ref()
    }

    /// Человек услышал ещё столько звука, чей бы он ни был.
    pub(super) fn sounded(&mut self, length: Duration) {
        self.allowance.earn(length);
    }

    /// Отдаёт блок файла: ждёт места, сколько понадобится, а сбой не прячет.
    pub(super) fn send_for_file(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        entry: &[f32],
    ) -> Result<Sending, GraphFailure> {
        let graph = self.graph.clone();
        let patience = graph.settings().file.patience;
        let Some(card) = graph.card() else {
            return Ok(Sending::Nowhere);
        };
        loop {
            let due = Instant::now() + patience;
            if let Some(slot) = self.line.submit(card, block, score, entry, due)? {
                return Ok(Sending::Card(slot));
            }
            if !self.line.wait_for_a_slot(card, patience)? {
                return Err(GraphFailure::FileLate);
            }
        }
    }

    pub(super) fn take_for_file(
        &mut self,
        block: &Block,
        sending: Sending,
        told: &mut Vec<f32>,
    ) -> Result<(), GraphFailure> {
        let graph = self.graph.clone();
        let (Some(card), Sending::Card(slot)) = (graph.card(), sending) else {
            return Err(GraphFailure::FileLate);
        };
        let began = Instant::now();
        let answer = self
            .line
            .take(card, slot, graph.settings().file.patience, told)?;
        let waited = began.elapsed();
        graph.meter().waited(waited);
        match answer {
            Answer::Taken => {
                graph.meter().card_answered(block, waited);
                Ok(())
            }
            Answer::Late => Err(GraphFailure::FileLate),
        }
    }

    /// Отдаёт блок живого звука, никого не дожидаясь: занято — значит, пропущен. Ждать места можно только до
    /// пуска. `history` — недавний вход, если отставшей видеокарте пора возвращаться.
    pub(super) fn send_live(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        entry: &[f32],
        stage: Stage,
        history: Option<&History>,
    ) -> Sending {
        let graph = self.graph.clone();
        let live = graph.settings().live;
        let Some(card) = graph.card() else {
            return Sending::Nowhere;
        };
        if let (State::Behind { until }, Some(history)) = (self.state, history)
            && Instant::now() >= until
        {
            self.line.start_over();
            self.overdue = None;
            let from = block.first_frame - i64::from(self.catch_up);
            self.state = State::CatchingUp {
                next: from.max(history.places().start),
            };
        }
        if let State::CatchingUp { next } = self.state {
            self.catch_up(next, block, score, history);
        }
        if self.state != State::Working {
            return Sending::Nowhere;
        }
        let began = Instant::now();
        let due = began
            + match stage {
                Stage::Starting => live.start_patience,
                Stage::Playing => live.patience,
            };
        let mut sent = self.line.submit(card, block, score, entry, due);
        if stage == Stage::Starting && matches!(sent, Ok(None)) {
            // После прыжка места ещё заняты блоками прошлого звучания, а нового пока никто не слышит.
            let freed = self.line.wait_for_a_slot(card, self.allowance.left(stage));
            let waited = began.elapsed();
            self.allowance.spend(stage, waited);
            graph.meter().waited(waited);
            sent = freed.and_then(|_| self.line.submit(card, block, score, entry, due));
        }
        match sent {
            Ok(Some(slot)) => Sending::Card(slot),
            Ok(None) => {
                self.fall_behind();
                Sending::Nowhere
            }
            Err(error) => {
                self.give_up_for_good(error.into());
                Sending::Nowhere
            }
        }
    }

    fn fall_behind(&mut self) {
        self.state = State::Behind {
            until: Instant::now() + self.graph.settings().live.return_after,
        };
    }

    /// Прогоняет через видеокарту недавний вход крупными блоками: столько, сколько есть свободных мест. Догнала —
    /// блок `block` получит уже она.
    fn catch_up(
        &mut self,
        mut next: i64,
        block: &Block,
        score: &PlayedScore,
        history: Option<&History>,
    ) {
        let graph = self.graph.clone();
        let (Some(card), Some(history)) = (graph.card(), history) else {
            return;
        };
        if next < history.places().start {
            // Нужный вход уже забыт: не вышло в этот раз, выйдет в следующий.
            self.fall_behind();
            return;
        }
        while next < block.first_frame {
            let left = u32::try_from(block.first_frame - next).unwrap_or(u32::MAX);
            let frames = left.min(self.line.longest_block());
            let part = Block {
                first_frame: next,
                frames: score.fitting_block(self.line.timing(), next, frames),
                ..*block
            };
            let mut entry = std::mem::take(&mut self.entry);
            history.read(part.places(), &mut entry);
            let sent = self.line.submit(card, &part, score, &entry, Instant::now());
            self.entry = entry;
            match sent {
                Ok(Some(slot)) => self.set_overdue(slot),
                Ok(None) => {
                    self.state = State::CatchingUp { next };
                    return;
                }
                Err(error) => {
                    self.give_up_for_good(error.into());
                    return;
                }
            }
            next = part.end();
        }
        self.state = State::Working;
        self.graph.meter().card_returned();
    }

    fn set_overdue(&mut self, slot: SlotNumber) {
        if let Some(older) = self.overdue.replace(slot) {
            self.line.give_up(older);
        }
    }

    /// Забирает блок к его сроку. Отвечает, получен ли он. Если прошлый блок опоздал, но уже доделан, в `before`
    /// ложится его последний отсчёт.
    pub(super) fn take_live(
        &mut self,
        block: &Block,
        sending: Sending,
        stage: Stage,
        told: &mut Vec<f32>,
        before: &mut Vec<f32>,
    ) -> bool {
        let graph = self.graph.clone();
        let (Some(card), Sending::Card(slot)) = (graph.card(), sending) else {
            before.clear();
            return false;
        };
        let began = Instant::now();
        let answer = self.line.take(card, slot, self.allowance.left(stage), told);
        let waited = began.elapsed();
        self.allowance.spend(stage, waited);
        graph.meter().waited(waited);
        match answer {
            Ok(Answer::Taken) => {
                graph.meter().card_answered(block, waited);
                let is_known = self.overdue.take().is_some_and(|late| {
                    matches!(self.line.last_frame_of(card, late, before), Ok(true))
                });
                if !is_known {
                    before.clear();
                }
                true
            }
            Ok(Answer::Late) => {
                graph.meter().card_was_late(block);
                self.set_overdue(slot);
                false
            }
            Err(error) => {
                self.give_up_for_good(error.into());
                false
            }
        }
    }
}
