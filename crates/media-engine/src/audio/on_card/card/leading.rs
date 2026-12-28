//! Живой звук: точный ход догоняет, короткий ведёт, пока точный в пути.
use super::{
    Answer, CardLine, CardSide, Chase, Convoy, Duration, GraphFailure, Ground, Handover, Haste,
    Instant, Listener, Need, Origin, Sending, SlotNumber, Stage, Walk, WalkNumber,
};
use crate::audio::on_card::{settings::LivePace, workshop::Card};
use gpu::Readiness;
use sound::Block;

/// Блок у видеокарты: каким ходом и в каком месте он едет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio::on_card) struct Given {
    pub(super) walk: WalkNumber,
    pub(super) slot: SlotNumber,
    /// Тот же блок у хода, который сейчас уступает место, и доля нового хода в начале и в конце блока.
    parting: Option<Parting>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parting {
    walk: WalkNumber,
    slot: SlotNumber,
    /// Сколько отсчётов смены уже позади и сколько их всего.
    passed: i64,
    length: i64,
}

impl Given {
    pub(super) const fn alone(walk: WalkNumber, slot: SlotNumber) -> Self {
        Self {
            walk,
            slot,
            parting: None,
        }
    }
}

/// Что видеокарта ответила на живой блок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio::on_card) enum Heard {
    /// Блок не пришёл к сроку.
    Late,
    /// Звучит один ход, вот его номер. `is_exact` — его звук не отличить от сплошной игры.
    One { walk: u32, is_exact: bool },
    /// Звучат оба: ход `walk` сменяет прежний.
    Both { walk: u32 },
}

/// Дождётся ли блок, до которого ведущий ход ещё не дошёл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::audio::on_card) enum Outlook {
    /// Да, если подождать прогрев.
    Wait,
    /// Нет: звук поведёт короткий ход, который начнёт с отсчёта `from`.
    Short { from: i64 },
    /// Ход догоняет, а звук пока ведёт эталон.
    NotNow,
    /// Ход дошёл, но мест у видеокарты нет: она держит прошлые блоки.
    Missed,
}

/// Блок, ради которого спрашивают.
#[derive(Clone, Copy)]
pub(in crate::audio::on_card) struct Wanted<'a> {
    pub(in crate::audio::on_card) block: &'a Block,
    /// Звучание только началось, и человек ещё ничего не слышал.
    pub(in crate::audio::on_card) is_opening: bool,
    /// Эталон этого блока не посчитает: кроме видеокарты, звук вести некому.
    pub(in crate::audio::on_card) is_alone: bool,
}

/// Первый кусок прогрева, пока скорость видеокарты неизвестна: по нему её и узнают.
const TRIAL_FRAMES: u32 = 512;
/// Мельче кусок не бывает: отправка стоила бы дороже его самого.
const LEAST_FRAMES: u32 = 64;
/// Короче этого ждать нечего.
const NAP: Duration = Duration::from_micros(50);
/// Столько кусков точный ход пробует догнать звук. Отстал ещё больше — видеокарта медленнее, чем играет звук.
const TRIAL_SLICES: u32 = 32;

impl CardSide {
    /// Продвигает всё, что можно, никого не дожидаясь: грузит точному ходу следующий кусок, а ведущему — блоки, до которых
    /// он дошёл. `edge` — отсчёт, до которого вход известен.
    pub(in crate::audio::on_card) fn advance<'a>(
        &mut self,
        edge: i64,
        waiting: impl Iterator<Item = (&'a Block, &'a mut Sending)>,
        ground: Ground<'_>,
        listener: &Listener,
    ) {
        if self.failure.is_some() || self.is_resting() {
            return;
        }
        if let Err(error) = self.try_to_advance(edge, waiting, ground, listener) {
            self.give_up_for_good(error.into());
        }
    }

    fn try_to_advance<'a>(
        &mut self,
        edge: i64,
        waiting: impl Iterator<Item = (&'a Block, &'a mut Sending)>,
        ground: Ground<'_>,
        listener: &Listener,
    ) -> gpu::Result<()> {
        let graph = self.graph.clone();
        let Some(card) = graph.card() else {
            return Ok(());
        };
        let mut waiting = waiting.peekable();
        let until = waiting.peek().map_or(edge, |(block, _)| block.first_frame);
        self.restart_if_lost(until, ground, &listener.convoy);
        let leader = self.leader;
        self.nudge(card, leader, until, ground, listener)?;
        // Погоня подождёт: сначала звук должен вести хоть кто-то.
        if self.walks[leader].next() >= until {
            self.chase(card, until, ground, listener)?;
        }
        for (block, sending) in waiting {
            if self.walks[self.leader].next() != block.first_frame {
                break;
            }
            match self.give(card, block, ground, listener)? {
                Some(given) => *sending = Sending::Card(given),
                None => break,
            }
        }
        Ok(())
    }

    /// Ведущий ход продолжает с места, где отстал.
    fn restart_if_lost(&mut self, until: i64, ground: Ground<'_>, convoy: &Convoy) {
        if let Some(nearest) = self.nearer_start(self.leader, until, ground) {
            self.restart(self.leader, nearest, convoy);
        }
    }

    /// Откуда ходу лучше начать с чистой памятью, чем идти дальше. `None` — пусть идёт: обычно он так ближе к цели.
    fn nearer_start(&self, walk: WalkNumber, until: i64, ground: Ground<'_>) -> Option<Origin> {
        /// Во столько раз путь с нынешнего места должен быть длиннее. При равных ход, который едва поспевает, начинал бы
        /// заново на каждом куске и не дошёл бы никогда.
        const WORTH_IT: i64 = 2;
        let next = self.walks[walk].next();
        if next >= until {
            return None;
        }
        let nearest = (ground.origin_before)(until);
        let is_forgotten = next < ground.known_from;
        let is_far = until - next > (until - nearest.from).saturating_mul(WORTH_IT);
        (is_forgotten || is_far).then_some(nearest)
    }

    fn restart(&mut self, walk: WalkNumber, origin: Origin, convoy: &Convoy) {
        self.note_recall(&origin);
        self.starts = self.starts.wrapping_add(1);
        self.walks[walk].start(origin, self.starts, convoy);
    }

    fn is_resting(&mut self) -> bool {
        let is_over = |until: &Instant| Instant::now() >= *until;
        self.rests_until = self.rests_until.filter(|until| !is_over(until));
        self.rests_until.is_some()
    }

    /// Точный ход идёт за звуком. Догнал — ведёт дальше он.
    fn chase(
        &mut self,
        card: &Card,
        until: i64,
        ground: Ground<'_>,
        listener: &Listener,
    ) -> gpu::Result<()> {
        let Some(chase) = self.chase else {
            return Ok(());
        };
        if self.walks[self.leader].exact_from() <= until {
            // Короткий ход сам дожил до точного: всё, чего в нём не было, уже отзвучало.
            self.chase = None;
            return Ok(());
        }
        if !listener.convoy.may_chase() {
            return Ok(());
        }
        if let Some(nearest) = self.nearer_start(chase.walk, until, ground) {
            if nearest.exact_from > until || chase.slices >= TRIAL_SLICES {
                // Входа для точного хода уже не помнят, или он всё отстаёт и отстаёт.
                self.give_the_chase_up(until);
                return Ok(());
            }
            self.restart(chase.walk, nearest, &listener.convoy);
        }
        if self.nudge(card, chase.walk, until, ground, listener)? {
            let slices = chase.slices + 1;
            let gap = until - self.walks[chase.walk].next();
            self.chase = Some(Chase { slices, ..chase });
            if slices >= TRIAL_SLICES && gap >= chase.gap {
                // Вечно отстающий только зря занимал бы видеокарту.
                self.give_the_chase_up(until);
            }
        }
        if self.chase.is_some() && self.walks[chase.walk].next() == until {
            self.hand_over(chase.walk, until);
        }
        Ok(())
    }

    fn give_the_chase_up(&mut self, place: i64) {
        self.chase = None;
        self.graph.meter().chase_given_up(place);
    }

    fn hand_over(&mut self, to: WalkNumber, place: i64) {
        let length = self.graph.settings().handover.as_secs_f64();
        let length = (length * f64::from(self.timing.rate.hertz())).round() as i64;
        let from = std::mem::replace(&mut self.leader, to);
        self.chase = None;
        self.graph.meter().handed_over();
        // Прежний ход уступает плавно, если сам не отстал.
        let is_in_step = self.walks[from].next() == place && length > 0;
        self.handover = is_in_step.then_some(Handover {
            from,
            begins: place,
            until: place + length,
        });
    }

    /// Грузит ходу следующий кусок прогрева, если прошлый вернулся. Отвечает, погрузил ли.
    fn nudge(
        &mut self,
        card: &Card,
        walk: WalkNumber,
        until: i64,
        ground: Ground<'_>,
        listener: &Listener,
    ) -> gpu::Result<bool> {
        let convoy = &listener.convoy;
        let (own, speed) = (&mut self.walks[walk], &self.speed);
        let live = self.graph.settings().live;
        let slice = live.warm_up_slice;
        if own.next() >= until {
            return Ok(false);
        }
        if own.is_carrying(card, speed, slice)? {
            // До пуска кусок и так дождутся, а посреди игры ждут изредка и недолго: иначе о скорости не узнать.
            let is_playing = listener.allowance.stage() == Stage::Playing;
            if is_playing && !own.is_slice_ashore() && speed.wants_measure() {
                let patience = patience_for_card(&live, listener).min(slice * 2);
                let began = Instant::now();
                own.wait_for_slice(card, convoy, patience, speed)?;
                let waited = began.elapsed();
                listener.allowance.spend(&live, waited);
                self.graph.meter().waited(waited);
            }
            return Ok(false);
        }
        let room = convoy.room_for_catching_up(slice)?;
        if room.is_zero() {
            return Ok(false);
        }
        let room = speed.frames_in(room).unwrap_or(TRIAL_FRAMES);
        let until = ground.snapshots.borrow().stop_before(own.next(), until);
        let loaded = own.catch_up(card, until, room.max(LEAST_FRAMES), ground, convoy)?;
        // Пока скорость неизвестна, считается, что карта не быстрее самого звука: лишний раз соседей не займут.
        let unknown = Duration::from_secs(1) * loaded / ground.shape.rate.hertz();
        convoy.count_catching_up(speed.time_for(i64::from(loaded)).unwrap_or(unknown));
        Ok(loaded > 0)
    }

    fn give(
        &mut self,
        card: &Card,
        block: &Block,
        ground: Ground<'_>,
        listener: &Listener,
    ) -> gpu::Result<Option<Given>> {
        let live = self.graph.settings().live;
        let patience = match listener.allowance.stage() {
            Stage::Starting => live.start_patience,
            Stage::Playing => live.patience,
        };
        let terms = (patience, Haste::Sounding);
        let walk = self.leader;
        let given = self.walks[walk].give(card, block, ground, terms, &listener.convoy)?;
        let Some(slot) = given else {
            return Ok(None);
        };
        let mut parting = None;
        if let Some(handover) = self.handover.filter(|own| block.first_frame < own.until) {
            let old = &mut self.walks[handover.from];
            let slot = old.give(card, block, ground, terms, &listener.convoy)?;
            parting = slot.map(|slot| Parting {
                walk: handover.from,
                slot,
                passed: block.first_frame - handover.begins,
                length: handover.until - handover.begins,
            });
        }
        if parting.is_none() {
            self.handover = None;
        }
        Ok(Some(Given {
            walk,
            slot,
            parting,
        }))
    }

    /// Ждёт ли блок общей отправки: сам или вместе с прогревом, который перед ним.
    pub(in crate::audio::on_card) fn is_loading(&self, sending: Sending, convoy: &Convoy) -> bool {
        match sending {
            Sending::Card(given) => self.walks[given.walk].line.is_loading(given.slot),
            Sending::Waiting => {
                let own = self.walks.iter().any(Walk::is_slice_ashore);
                self.failure.is_none() && (own || convoy.is_catching_up_ashore())
            }
            Sending::Nowhere => false,
        }
    }

    /// Что делать с блоком, до которого ведущий ход ещё не дошёл.
    pub(in crate::audio::on_card) fn outlook(
        &self,
        wanted: Wanted<'_>,
        listener: &Listener,
    ) -> Outlook {
        if self.failure.is_some() || self.rests_until.is_some() {
            return Outlook::NotNow;
        }
        let live = self.graph.settings().live;
        let left = patience_for_card(&live, listener);
        let place = wanted.block.first_frame;
        let behind = place - self.walks[self.leader].next();
        if behind <= 0 {
            // Ход дошёл, но места заняты блоками прошлого звучания или прогревом. Пока графа не слышно, их ждут.
            let is_unheard = wanted.is_opening || listener.allowance.stage() == Stage::Starting;
            let is_full = self.walks[self.leader].line.is_full();
            let may_wait = behind == 0 && is_full && is_unheard && !left.is_zero();
            return if may_wait {
                Outlook::Wait
            } else if self.walks[self.leader].is_catching_up() {
                // Места занял собственный прогрев. Это не опоздание: он вернётся, и ход пойдёт дальше с этого же отсчёта.
                Outlook::NotNow
            } else {
                Outlook::Missed
            };
        }
        if !wanted.is_opening && !wanted.is_alone {
            // Звук ведёт эталон, а видеокарта догоняет сама.
            return Outlook::NotNow;
        }
        // Другая половина остаётся самому звуку: коротким ходом его ещё надо посчитать.
        let budget = left / 2;
        let speed = &self.speed;
        let is_in_time = match speed.time_for(behind) {
            Some(time) if speed.is_settled() => time <= budget,
            Some(_) | None => !budget.is_zero(),
        };
        if is_in_time {
            return Outlook::Wait;
        }
        let affordable = i64::from(speed.frames_in(budget.mul_f64(0.75)).unwrap_or(0));
        Outlook::Short {
            from: place - affordable.min(behind),
        }
    }

    /// Ждёт, пока вернётся то, что мешает ведущему ходу. Срок вышел — ответит об этом следующий [`Self::outlook`].
    pub(in crate::audio::on_card) fn wait_for_progress(&mut self, listener: &Listener) {
        if let Err(error) = self.try_to_wait(listener) {
            self.give_up_for_good(error.into());
        }
    }

    fn try_to_wait(&mut self, listener: &Listener) -> gpu::Result<()> {
        let graph = self.graph.clone();
        let Some(card) = graph.card() else {
            return Ok(());
        };
        let (live, convoy) = (graph.settings().live, &listener.convoy);
        let patience = patience_for_card(&live, listener);
        let began = Instant::now();
        let leader = &mut self.walks[self.leader];
        if leader.is_carrying(card, &self.speed, live.warm_up_slice)? {
            leader.wait_for_slice(card, convoy, patience, &self.speed)?;
        } else {
            // Своего прогрева в пути нет: место на рейсе заняли соседи.
            convoy.depart_early();
            if convoy.wait_for_catching_up(patience)? == Readiness::Ready {
                leader.line.wait_for_a_slot(convoy, patience)?;
            }
        }
        if began.elapsed() < NAP {
            // Мешал досрочный рейс соседа: спрашивать о нём без передышки — жечь процессор.
            std::thread::sleep(NAP);
        }
        let waited = began.elapsed();
        listener.allowance.spend(&live, waited);
        graph.meter().waited(waited);
        Ok(())
    }

    /// Звук с отсчёта `place` поведёт короткий ход, а тот, что вёл до сих пор, станет догонять.
    pub(in crate::audio::on_card) fn open_short(
        &mut self,
        origin: Origin,
        place: i64,
        listener: &Listener,
    ) {
        if self.chase.is_none() {
            let walk = self.leader;
            if let Err(error) = self.take_spare_walk() {
                self.give_up_for_good(error);
                return;
            }
            self.chase = Some(Chase {
                walk,
                gap: place - self.walks[walk].next(),
                slices: 0,
            });
        }
        self.handover = None;
        self.restart(self.leader, origin, &listener.convoy);
    }

    /// На сколько отсчётов ведущий ход отстал от отсчёта `place`.
    #[cfg(test)]
    pub(in crate::audio::on_card) fn lag(&self, place: i64) -> i64 {
        place - self.walks[self.leader].next()
    }

    fn take_spare_walk(&mut self) -> Result<(), GraphFailure> {
        if self.walks.len() == 1 {
            let Some(card) = self.graph.card() else {
                return Ok(());
            };
            let line = CardLine::new(&self.graph, card, self.timing.clone(), self.channels)?;
            self.walks.push(Walk::new(line));
        }
        self.leader = 1 - self.leader;
        Ok(())
    }

    /// Блок ушёл без видеокарты: она отдохнёт, а потом ведущий ход догонит с того же места.
    pub(in crate::audio::on_card) fn miss(&mut self, convoy: &Convoy) {
        if self.failure.is_none() && self.rests_until.is_none() {
            self.rests_until = Some(Instant::now() + self.graph.settings().live.return_after);
            self.is_returning = true;
            self.handover = None;
            self.walks[self.leader].take_ashore(convoy);
        }
    }

    /// Забирает блок к его сроку. Если прошлого блока не услышали, но он уже доделан, в `before` ложится его последний
    /// отсчёт.
    pub(in crate::audio::on_card) fn take_live(
        &mut self,
        block: &Block,
        given: Given,
        listener: &Listener,
        told: &mut Vec<f32>,
        before: &mut Vec<f32>,
    ) -> Heard {
        let graph = self.graph.clone();
        let Some(card) = graph.card() else {
            before.clear();
            return Heard::Late;
        };
        let walk = &mut self.walks[given.walk];
        let voyage = walk.line.voyage_of(given.slot);
        let live = graph.settings().live;
        let Listener {
            allowance, convoy, ..
        } = listener;
        let began = Instant::now();
        let patience = patience_for_card(&live, listener);
        let answer = walk.take(card, convoy, given.slot, patience, (told, before));
        let waited = began.elapsed();
        allowance.spend(&live, waited);
        graph.meter().waited(waited);
        let trace = walk.line.trace_of(voyage.as_deref());
        match answer {
            Ok(Answer::Taken) => {
                graph.meter().card_answered(block, trace, waited);
                if std::mem::take(&mut self.is_returning) {
                    graph.meter().card_returned();
                }
                let own = &self.walks[given.walk];
                let walk = own.serial();
                // Точность набирается посреди блока: короче него её не различают.
                let is_exact = own.exact_from() < block.end();
                match given.parting {
                    Some(parting) if self.blend(card, block, parting, listener, told) => {
                        Heard::Both { walk }
                    }
                    _ => Heard::One { walk, is_exact },
                }
            }
            Ok(Answer::Late) => {
                graph.meter().card_was_late(block, trace);
                convoy.hold_chases(live.return_after);
                Heard::Late
            }
            Err(error) => {
                self.give_up_for_good(error.into());
                Heard::Late
            }
        }
    }

    /// Подмешивает к новому ходу прежний. Отвечает, пришёл ли его блок: опоздавшего не ждут.
    fn blend(
        &mut self,
        card: &Card,
        block: &Block,
        parting: Parting,
        listener: &Listener,
        told: &mut [f32],
    ) -> bool {
        let live = self.graph.settings().live;
        let patience = patience_for_card(&live, listener);
        let (mut old, mut before) = (Vec::new(), Vec::new());
        let walk = &mut self.walks[parting.walk];
        let answer = walk.take(
            card,
            &listener.convoy,
            parting.slot,
            patience,
            (&mut old, &mut before),
        );
        if !matches!(answer, Ok(Answer::Taken)) {
            return false;
        }
        let channels = block.layout.channels();
        let frames = told.chunks_mut(channels).zip(old.chunks(channels));
        for (passed, (fresh, old)) in (parting.passed..).zip(frames) {
            let share = (passed as f32 / parting.length as f32).min(1.0);
            for (fresh, old) in fresh.iter_mut().zip(old) {
                *fresh = old + (*fresh - old) * share;
            }
        }
        true
    }
}

/// Сколько ещё можно ждать видеокарту. До первого звука часть времени остаётся эталону: карта, которая так и не ответила,
/// не вправе съесть и её, иначе первый кусок промолчит.
fn patience_for_card(live: &LivePace, listener: &Listener) -> Duration {
    const SHARE_OF_REFERENCE: u32 = 4;
    let left = listener.allowance.left(live, Need::Wait);
    match listener.allowance.stage() {
        Stage::Starting => left.saturating_sub(live.start_patience / SHARE_OF_REFERENCE),
        Stage::Playing => left,
    }
}
