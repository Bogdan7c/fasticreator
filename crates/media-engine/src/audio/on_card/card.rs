//! Видеокарта глазами графа: в каком она состоянии и можно ли отдать ей блок прямо сейчас.
use super::{
    allowance::{Allowance, Need, Stage},
    failure::GraphFailure,
    history::History,
    line::{Answer, CardLine},
    slots::SlotNumber,
    workshop::PreparedGraph,
};
use gpu::Lane;
use sound::{Block, PlayedScore, Timing};
use std::time::Instant;
use trace::FrameTrace;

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

/// Блок живого звука, который предлагают видеокарте.
#[derive(Clone, Copy)]
pub(super) struct Offer<'a> {
    pub(super) block: &'a Block,
    pub(super) score: &'a PlayedScore,
    pub(super) entry: &'a [f32],
    /// Блок — прогрев: его никто не услышит, и подождать для него места можно.
    pub(super) is_warm_up: bool,
    /// Недавний вход, если отставшей видеокарте пора возвращаться.
    pub(super) history: Option<&'a History>,
}

pub(super) struct CardSide {
    graph: PreparedGraph,
    line: CardLine,
    state: State,
    /// С какого мига отставшая видеокарта возвращается. Вернулась она, когда её блок услышали: отправить — ещё не
    /// значит успеть, после простоя карта просыпается десятки миллисекунд.
    returning_since: Option<Instant>,
    /// Почему видеокарту больше не зовут.
    failure: Option<GraphFailure>,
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
            returning_since: None,
            failure: None,
            catch_up,
            overdue: None,
            entry: Vec::new(),
        }))
    }

    pub(super) fn work_for(&mut self, work: FrameTrace) {
        self.line.work_for(work);
    }

    /// Новое звучание: в памяти графа тишина. Отставшая видеокарта начинает вместе со всеми, и сломавшийся узел тоже:
    /// вчерашнего не-числа в памяти уже нет. Потерянное устройство само не вернётся.
    pub(super) fn start_over(&mut self) {
        self.line.start_over();
        self.overdue = None;
        self.returning_since = None;
        if self.is_node_broken() {
            self.failure = None;
            self.graph.meter().card_returned();
        } else if self.state == State::Gone {
            return;
        }
        self.state = State::Working;
    }

    /// Видеокарту не зовут из-за узла: сама она в порядке.
    pub(super) const fn is_node_broken(&self) -> bool {
        matches!(self.failure, Some(GraphFailure::Node(_)))
    }

    /// В памяти графа снова тишина: он спал.
    pub(super) fn forget_sound(&mut self) {
        self.line.forget_sound();
    }

    /// Больше не зовёт видеокарту в этом звучании: устройство потеряно или узел сломан.
    pub(super) fn give_up_for_good(&mut self, failure: GraphFailure) {
        if self.state != State::Gone {
            self.state = State::Gone;
            self.failure = Some(failure);
            self.graph.meter().card_failed();
        }
    }

    /// Причина, по которой видеокарту не зовут. `None` — она в строю или скоро вернётся.
    pub(super) fn failure(&self) -> Option<&GraphFailure> {
        self.failure.as_ref()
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
            if !self.line.wait_for_a_slot(patience)? {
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
        let trace = self.line.trace_of(slot);
        let began = Instant::now();
        let answer = self
            .line
            .take(card, slot, graph.settings().file.patience, told)?;
        let waited = began.elapsed();
        graph.meter().waited(waited);
        match answer {
            Answer::Taken => {
                graph.meter().card_answered(block, trace, waited);
                Ok(())
            }
            Answer::Late => Err(GraphFailure::FileLate),
        }
    }

    /// Отдаёт блок живого звука, никого не дожидаясь: занято — значит, пропущен. Места ждут только до пуска и на
    /// прогреве, и то не дольше общего запаса.
    pub(super) fn send_live(&mut self, offer: Offer<'_>, allowance: &Allowance) -> Sending {
        let Offer {
            block,
            score,
            entry,
            is_warm_up,
            history,
        } = offer;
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
            self.returning_since = Some(Instant::now());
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
        let stage = allowance.stage();
        let began = Instant::now();
        let due = began
            + match stage {
                Stage::Starting => live.start_patience,
                Stage::Playing => live.patience,
            };
        let mut sent = self.line.submit(card, block, score, entry, due);
        let may_wait = is_warm_up || stage == Stage::Starting;
        if may_wait && matches!(sent, Ok(None)) {
            // Места ещё заняты прогревом или блоками прошлого звучания, а нового пока никто не слышит.
            let patience = allowance.left(&live, Need::Wait);
            let freed = self.line.wait_for_a_slot(patience);
            let waited = began.elapsed();
            allowance.spend(&live, waited);
            graph.meter().waited(waited);
            sent = freed.and_then(|_| self.line.submit(card, block, score, entry, due));
        }
        match sent {
            Ok(Some(slot)) => Sending::Card(slot),
            // Все места заняло догоняющее. Этот блок видеокарта получит следом: начни она сначала, места кончились бы на
            // том же самом отсчёте, и так без конца.
            Ok(None) if self.may_go_on_returning() => {
                self.state = State::CatchingUp {
                    next: block.first_frame,
                };
                Sending::Nowhere
            }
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

    /// Возвращается ли видеокарта и не слишком ли долго. Срок тот же, что и отдых: занятую карту зовут не чаще, чем
    /// оставляют в покое.
    fn may_go_on_returning(&self) -> bool {
        let patience = self.graph.settings().live.return_after;
        self.returning_since
            .is_some_and(|since| since.elapsed() < patience)
    }

    fn fall_behind(&mut self) {
        self.returning_since = None;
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
        allowance: &Allowance,
        told: &mut Vec<f32>,
        before: &mut Vec<f32>,
    ) -> bool {
        let graph = self.graph.clone();
        let (Some(card), Sending::Card(slot)) = (graph.card(), sending) else {
            before.clear();
            return false;
        };
        let trace = self.line.trace_of(slot);
        let began = Instant::now();
        let live = graph.settings().live;
        let patience = allowance.left(&live, Need::Wait);
        let answer = self.line.take(card, slot, patience, told);
        let waited = began.elapsed();
        allowance.spend(&live, waited);
        graph.meter().waited(waited);
        match answer {
            Ok(Answer::Taken) => {
                graph.meter().card_answered(block, trace, waited);
                if self.returning_since.take().is_some() {
                    graph.meter().card_returned();
                }
                let is_known = self.overdue.take().is_some_and(|late| {
                    matches!(self.line.last_frame_of(card, late, before), Ok(true))
                });
                if !is_known {
                    before.clear();
                }
                true
            }
            Ok(Answer::Late) => {
                graph.meter().card_was_late(block, trace);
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
