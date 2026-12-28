//! Чьим звуком прозвучит блок: видеокарты, эталона или того, что велит политика.
use super::{GraphRun, Need, Pending, Sending};
use crate::audio::on_card::{
    card::Heard,
    failure::{FaultReason, GraphFailure, NodeFault},
    listener::Urgency,
    outlet::Voice,
    settings::LatePolicy,
    standby::{Deadline, Past},
};
use sound::Block;
use std::time::Instant;

impl GraphRun {
    /// Кладёт ответ блока в `told`, а в `before` — отсчёт того же источника прямо перед блоком, если он известен.
    pub(super) fn hear(
        &mut self,
        pending: &Pending,
        before: &mut Vec<f32>,
    ) -> Result<Voice, GraphFailure> {
        let block = &pending.block;
        let generation = block.generation;
        match pending.need {
            Need::Asleep => {
                self.keep_silent(block, before);
                return Ok(Voice::Asleep);
            }
            Need::Nobody => {
                self.keep_silent(block, before);
                return Ok(Voice::Skipped);
            }
            Need::Answer => {}
        }
        match self.hear_card(pending, before)? {
            Heard::One { walk, is_exact } => {
                self.count_roughness(block, is_exact);
                return Ok(Voice::Card { generation, walk });
            }
            Heard::Both { walk } => {
                self.count_roughness(block, false);
                // Смена начинается с того, чем кончил прежний ход: шва нет.
                before.clear();
                before.extend_from_slice(self.outlet.last());
                return Ok(Voice::Changing { generation, walk });
            }
            Heard::Late => {}
        }
        if let Some(is_exact) = self.hear_reference(block, before) {
            self.count_roughness(block, is_exact);
            return Ok(Voice::Reference(generation));
        }
        self.follow_policy(block, before);
        let trace = self.listener.work.trace();
        self.show.graph().meter().nobody_answered(block, trace);
        Ok(Voice::Policy)
    }

    /// Ведёт счёт блокам, в которых ещё нет хвостов старого звука, и рассказывает, когда они проступили.
    fn count_roughness(&mut self, block: &Block, is_exact: bool) {
        let meter = self.show.graph().meter();
        if is_exact {
            if self.rough_for > 0 {
                meter.became_exact(block, self.rough_for);
            }
            self.rough_for = 0;
            return;
        }
        meter.sounded_roughly(block, self.rough_for == 0);
        self.rough_for += i64::from(block.frames);
    }

    fn keep_silent(&mut self, block: &Block, before: &mut Vec<f32>) {
        self.told.clear();
        self.told.resize(block.samples(), 0.0);
        before.clear();
        before.resize(self.channels(), 0.0);
    }

    /// Забирает блок у видеокарты. Отказ для файла — ошибка, а для живого звука — повод больше её не звать и один раз
    /// назвать причину.
    fn hear_card(
        &mut self,
        pending: &Pending,
        before: &mut Vec<f32>,
    ) -> Result<Heard, GraphFailure> {
        let (block, channels) = (&pending.block, self.channels());
        let Some(card) = &mut self.card else {
            return Ok(Heard::Late);
        };
        before.resize(channels, 0.0);
        let heard = match (self.listener.urgency, pending.sending) {
            (Urgency::File, sending) => {
                let convoy = &self.listener.convoy;
                card.take_for_file(block, sending, convoy, &mut self.told)?;
                Heard::One {
                    walk: 0,
                    is_exact: true,
                }
            }
            (Urgency::Live, Sending::Card(given)) => {
                card.take_live(block, given, &self.listener, &mut self.told, before)
            }
            (Urgency::Live, Sending::Waiting | Sending::Nowhere) => Heard::Late,
        };
        let is_heard = heard != Heard::Late;
        if is_heard && self.told.iter().all(|sample| sample.is_finite()) {
            return Ok(heard);
        }
        if is_heard {
            // Не-число останется в памяти графа, пока её не очистят: до тех пор видеокарту с ним не зовём.
            let checked = self.show.graph().checked();
            card.give_up_for_good(GraphFailure::Node(NodeFault {
                node: checked.steps()[checked.exit()].node.id(),
                reason: FaultReason::NotANumber("while playing".into()),
            }));
        }
        before.clear();
        if let Some(failure) = card.failure() {
            if self.listener.urgency == Urgency::File {
                return Err(failure.clone());
            }
            if !std::mem::replace(&mut self.has_complained, true) {
                self.complaint = Some(failure.clone());
            }
        }
        Ok(Heard::Late)
    }

    /// Считает блок эталоном. Отвечает, точен ли звук; `None` — не вышло: у графа эталона может не быть, а у того, что
    /// есть, — не хватить времени.
    fn hear_reference(&mut self, block: &Block, before: &mut Vec<f32>) -> Option<bool> {
        let mut standby = self.standby.take()?;
        let graph = self.show.graph();
        let deadline = match self.listener.urgency {
            Urgency::File => Deadline::None,
            Urgency::Live => Deadline::Stock {
                allowance: &self.listener.allowance,
                pace: &graph.settings().live,
            },
        };
        let began = Instant::now();
        let mut told = std::mem::take(&mut self.told);
        let origin = |from: i64| self.origin(from, block.first_frame);
        let past = Past {
            score: &self.score,
            history: &self.history,
            earliest: self.start.earliest.max(self.known_from()),
            depth: self.depth_before(block.first_frame).frames,
            origin: &origin,
        };
        let answer = standby.answer(block, past, &mut told, deadline);
        self.told = told;
        if self.listener.urgency == Urgency::Live {
            graph.meter().reference_took(began.elapsed());
        }
        if answer.is_some() {
            before.clear();
            before.extend_from_slice(standby.before());
            standby.keep_last(&self.told);
            let trace = self.listener.work.trace();
            graph.meter().reference_answered(block, trace);
        }
        self.is_standby_silent = answer.is_none();
        self.standby = Some(standby);
        answer
    }

    /// Ни видеокарта, ни эталон блока не посчитали: звучит объявленное в настройках, а не прошлый блок.
    fn follow_policy(&mut self, block: &Block, before: &mut Vec<f32>) {
        match self.settings().late {
            LatePolicy::Silence => self.keep_silent(block, before),
            LatePolicy::Unprocessed => {
                let first = block.first_frame - i64::from(self.timing.latency);
                let end = first + i64::from(block.frames);
                self.history.read(first..end, &mut self.told);
                self.history.read(first - 1..first, before);
            }
        }
    }

    /// Прижимает опасные выбросы к пределу: дальше по тракту их уже никто не ждёт.
    pub(super) fn clamp(&mut self, block: &Block) {
        let limit = self.settings().loudest();
        let mut clamped = 0;
        for sample in &mut self.told {
            if sample.abs() > limit {
                *sample = sample.clamp(-limit, limit);
                clamped += 1;
            }
        }
        if clamped > 0 {
            self.show.graph().meter().clamped(block, clamped);
        }
    }
}
