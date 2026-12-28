//! Граф, который сейчас звучит: режет вход на блоки, отдаёт их видеокарте и склеивает ответы.
//!
//! Поток звука не реального времени и работает с запасом, поэтому ждать блок до его срока он может, а дольше —
//! нет. Опоздавший блок считает процессорный эталон. Эталона нет — действует политика из настроек. Для файла сроков нет:
//! там любой пропуск — ошибка.
use super::{
    card::{CardSide, Outlook, Sending, Wanted},
    failure::GraphFailure,
    history::History,
    listener::{Listener, Urgency},
    outlet::{Outlet, Told},
    settings::{GraphSettings, frames_of},
    snapshots::Snapshots,
    standby::Standby,
    walk::Ground,
    warmth::{measure, played},
    workshop::TrackGraph,
};
use crate::timeline::AudioFormat;
use sound::{Block, Direction, Generation, Lasting, Layout, Onset, PlayedScore, Timing};
use std::{cell::RefCell, collections::VecDeque};

mod hearing;
mod starting;
pub(in crate::audio) use starting::Start;
use starting::depth_of;

/// Кому нужен ответ на блок.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// Человеку или следующему графу.
    Answer,
    /// Никому: блок только восстанавливает состояние.
    Nobody,
    /// Граф спит: ответ — тишина, и считать её незачем.
    Asleep,
}

/// Блок, ответа на который ещё не забрали.
struct Pending {
    block: Block,
    sending: Sending,
    need: Need,
}

/// Кто отправляет погруженное, когда нужен ответ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Departures {
    /// Сам граф, и тут же ждёт.
    Own,
    /// Сведение: сначала погрузят и соседи. Граф останавливается и ждёт следующего вызова.
    Shared,
}

pub(in crate::audio) struct GraphRun {
    show: TrackGraph,
    format: AudioFormat,
    listener: Listener,
    /// Партитура, которая звучит: после правки в ней и старое прошлое, и новое будущее.
    score: PlayedScore,
    timing: Timing,
    card: Option<CardSide>,
    standby: Option<Standby>,
    history: History,
    snapshots: RefCell<Snapshots>,
    /// Прогрев, под который занята память.
    remembers: i64,
    /// Вход, которого ещё не набралось на блок. Первый его отсчёт — `fed`.
    entry: Vec<f32>,
    fed: i64,
    /// Длина следующего блока.
    next_frames: u32,
    start: Start,
    /// Отсчёт, с которого видеокарта начинает считать. Блок обязан начаться ровно здесь: в середину ход не войдёт.
    enters_at: i64,
    pending: VecDeque<Pending>,
    generation: Generation,
    /// Сколько отсчётов подряд на входе тишина.
    silent_for: u64,
    told: Vec<f32>,
    outlet: Outlet,
    /// Эталон не успел с прошлым блоком: на него сейчас не положиться.
    is_standby_silent: bool,
    /// Сколько отсчётов подряд звучит неточно. Ноль — звук не отличить от сплошной игры.
    rough_for: i64,
    /// Новая версия графа не завелась: играет прежняя, а причину ещё не назвали.
    refused: Option<TrackGraph>,
    complaint: Option<GraphFailure>,
    /// О потере видеокарты или поломке узла уже сказано.
    has_complained: bool,
}

/// Столько блоков входа помнят сверх нужного: отставшая видеокарта догоняет не за один раз, а вход идёт дальше.
const RETURNING_BLOCKS: usize = 3;

impl GraphRun {
    /// Занимает всю память графа: дальше блоки её не просят. Только второй ход займёт своё, если понадобится. Видеокарта
    /// отказала — человек всё равно услышит то, что велят настройки: эталон или объявленную политику. Файлу такая
    /// замена не годится.
    pub(in crate::audio) fn new(
        show: &TrackGraph,
        format: AudioFormat,
        listener: &Listener,
    ) -> Result<Self, GraphFailure> {
        let urgency = listener.urgency;
        let graph = show.graph();
        let settings = graph.settings();
        let score = played(show, format);
        let timing = measure(show, &score, format)?;
        let channels = format.channels.max(1);
        let depth = depth_of(timing.warm_up, &timing, settings, urgency);
        let standby = || Standby::new(graph, &timing, channels);
        let mut complaint = None;
        let (card, standby) = match (CardSide::open(graph, &timing, channels), urgency) {
            (Some(Ok(card)), Urgency::File) => (Some(card), None),
            (Some(Err(failure)), Urgency::File) => return Err(failure),
            (Some(Ok(card)), Urgency::Live) => (Some(card), standby()),
            (Some(Err(failure)), Urgency::Live) => {
                graph.meter().card_failed();
                complaint = Some(failure);
                (None, standby())
            }
            // Без видеокарты граф готовят, только когда эталон есть у каждого узла.
            (None, _) => (None, standby()),
        };
        let longest = settings.longest_block() as usize;
        let ahead = settings.live.blocks_ahead.max(settings.file.blocks_ahead) as usize;
        let is_remembered = urgency == Urgency::Live || standby.is_some();
        // Самый старый блок в пути начинается на `ahead + 1` блоков раньше края входа, а прогрев нужен до него.
        let room = if is_remembered && graph.checked().hears_entry() {
            usize::try_from(depth.frames).unwrap_or(0) + (ahead + 1 + RETURNING_BLOCKS) * longest
        } else {
            0
        };
        // Снимок верен, пока граф зависит только от ручек.
        let snapshots = match &card {
            Some(card) if urgency == Urgency::Live && !graph.checked().hears_entry() => {
                let rate = format.sample_rate;
                Snapshots::new(&settings.live, card.state_bytes(), depth.frames, rate)
            }
            _ => Snapshots::none(),
        };
        let channels = usize::from(channels);
        Ok(Self {
            show: show.clone(),
            format,
            listener: listener.clone(),
            score,
            timing,
            card,
            standby,
            history: History::new(room, channels),
            snapshots: RefCell::new(snapshots),
            remembers: depth.frames,
            entry: Vec::with_capacity(2 * longest * channels),
            fed: 0,
            next_frames: 0,
            start: Start::at_the_beginning(),
            enters_at: 0,
            pending: VecDeque::with_capacity(ahead + 1),
            generation: Generation::default(),
            silent_for: 0,
            told: Vec::with_capacity(longest * channels),
            outlet: Outlet::new(channels),
            is_standby_silent: false,
            rough_for: 0,
            refused: None,
            has_complained: complaint.is_some(),
            complaint,
        })
    }

    /// Этот ли граф здесь звучал. Ручки могли с тех пор и поменяться.
    pub(in crate::audio) fn plays(&self, show: &TrackGraph) -> bool {
        self.show.graph().same_as(show.graph())
    }

    /// Тот же граф после прыжка: занятая память служит дальше, если её хватает.
    pub(in crate::audio) fn reused(
        mut self,
        show: &TrackGraph,
        format: AudioFormat,
        listener: &Listener,
    ) -> Result<Self, GraphFailure> {
        let is_same_listener = self.listener.urgency == listener.urgency;
        if self.plays(show) && self.format == format && is_same_listener {
            self.listener = listener.clone();
            if self.show == *show {
                return Ok(self);
            }
            let score = played(show, format);
            let timing = measure(show, &score, format)?;
            if self.has_room_for(&timing) {
                self.snapshots.get_mut().forget();
                (self.show, self.score, self.timing) = (show.clone(), score, timing);
                return Ok(self);
            }
        }
        Self::new(show, format, listener)
    }

    /// Хватит ли занятой памяти, если у графа станет такое время.
    fn has_room_for(&self, timing: &Timing) -> bool {
        let depth = depth_of(
            timing.warm_up,
            timing,
            &self.settings(),
            self.listener.urgency,
        );
        timing.steps == self.timing.steps
            && timing.longest_block == self.timing.longest_block
            && depth.frames <= self.remembers
    }

    fn settings(&self) -> GraphSettings {
        *self.show.graph().settings()
    }

    fn channels(&self) -> usize {
        usize::from(self.format.channels.max(1))
    }

    fn hears_entry(&self) -> bool {
        self.show.graph().checked().hears_entry()
    }

    fn is_live(&self) -> bool {
        self.listener.urgency == Urgency::Live
    }

    /// На сколько отсчётов граф читает вход вперёд своего ответа.
    pub(in crate::audio) fn reads_ahead(&self) -> usize {
        let settings = self.settings();
        let ahead = settings.live.blocks_ahead.max(settings.file.blocks_ahead) as usize;
        // Кроме отправленных вперёд есть блок, которого ждут, и блок, который ещё набирается.
        self.timing.latency as usize + (ahead + 2) * settings.longest_block() as usize
    }

    fn throw_away(&mut self) {
        self.show.graph().meter().threw_away(self.pending.len());
        self.pending.clear();
    }

    /// Причина, по которой не завелась новая версия графа. Прежняя продолжает звучать.
    pub(in crate::audio) fn take_complaint(&mut self) -> Option<GraphFailure> {
        self.complaint.take()
    }

    /// Показывает свежий граф: ручку повернули или узлы переставили. Новое слышно со следующего блока.
    pub(in crate::audio) fn show(
        &mut self,
        show: &TrackGraph,
        ready: &mut Vec<f32>,
    ) -> Result<(), GraphFailure> {
        if self.show == *show || self.refused.as_ref() == Some(show) {
            return Ok(());
        }
        // Не-число из памяти сломанного узла уходит только вместе с ней: с новыми ручками он начинает заново.
        let is_broken = self.card.as_ref().is_some_and(CardSide::is_node_broken);
        if self.plays(show) && !is_broken {
            let score = played(show, self.format);
            let timing = match measure(show, &score, self.format) {
                Ok(timing) => timing,
                Err(failure) => {
                    self.refuse(show, failure);
                    return Ok(());
                }
            };
            if self.has_room_for(&timing) {
                let glide = frames_of(self.settings().glide, self.format.sample_rate);
                // Прежние ручки помнят, пока по прошлому звуку ещё может пройти догоняющий.
                let kept_from = self.fed - self.remembers - self.reads_ahead() as i64;
                let kept_from = kept_from - i64::from(timing.latency);
                self.score = score.after(&self.score, self.fed, glide, kept_from);
                self.timing = timing;
                self.show = show.clone();
                // Дальше прежние ручки слышны ещё весь прогрев.
                let clean_from = self.fed + i64::from(glide) + self.longest_warm_up();
                self.snapshots.get_mut().knobs_turned(clean_from);
                self.plan_next();
                return Ok(());
            }
        }
        self.replace(show, ready)
    }

    /// Новая версия не завелась: дальше звучит прежняя.
    fn refuse(&mut self, show: &TrackGraph, failure: GraphFailure) {
        self.refused = Some(show.clone());
        self.complaint = Some(failure);
    }

    /// Меняет план посреди звучания. Новый прогревается на том, что помнит старый, и подхватывает звук на границе
    /// блока.
    fn replace(&mut self, show: &TrackGraph, ready: &mut Vec<f32>) -> Result<(), GraphFailure> {
        let mut next = match Self::new(show, self.format, &self.listener) {
            // Версия, которую некому считать, хуже прежней: та ещё звучит.
            Err(failure)
            | Ok(Self {
                card: None,
                standby: None,
                complaint: Some(failure),
                ..
            }) => {
                self.refuse(show, failure);
                return Ok(());
            }
            Ok(next) => next,
        };
        self.throw_away();
        let known = self.history.places();
        let heard_from = self.outlet.next();
        let from = heard_from.saturating_sub(next.warm_up_before(heard_from));
        let from = from.max(known.start).min(heard_from);
        next.generation = self.generation.next();
        next.begin_at(Start {
            from,
            ready_from: from.max(self.start.ready_from).min(heard_from),
            needed_from: heard_from,
            heard_from,
            earliest: self.start.earliest,
        });
        next.outlet.go_on_after(&self.outlet);
        let mut remembered = Vec::new();
        self.history.read(from..known.end, &mut remembered);
        remembered.extend_from_slice(&self.entry);
        *self = next;
        self.process(&remembered, ready)
    }

    /// Принимает следующий кусок входа и дописывает в `ready` всё, что уже готово. Ответ стоит на своём месте:
    /// задержка графа вычтена.
    pub(in crate::audio) fn process(
        &mut self,
        sound: &[f32],
        ready: &mut Vec<f32>,
    ) -> Result<(), GraphFailure> {
        self.accept(sound, ready, Departures::Own)
    }

    /// То же, но без собственных отправок: упёрся в неё — остановился на полпути, и [`Self::needs_departure`] об этом скажет.
    /// Продолжит со следующего вызова, даже пустого.
    pub(in crate::audio) fn feed(
        &mut self,
        sound: &[f32],
        ready: &mut Vec<f32>,
    ) -> Result<(), GraphFailure> {
        self.accept(sound, ready, Departures::Shared)
    }

    fn accept(
        &mut self,
        sound: &[f32],
        ready: &mut Vec<f32>,
        departures: Departures,
    ) -> Result<(), GraphFailure> {
        if let Some(card) = &mut self.card {
            card.work_for(self.listener.work.trace());
        }
        self.entry.extend_from_slice(sound);
        self.collect_due(ready, departures)?;
        while self.entry.len() >= self.next_frames as usize * self.channels() {
            self.send()?;
            self.collect_due(ready, departures)?;
        }
        Ok(())
    }

    /// Забирает всё, кроме блоков, отправленных вперёд. Останавливается, если дальше нужна общая отправка.
    fn collect_due(
        &mut self,
        ready: &mut Vec<f32>,
        departures: Departures,
    ) -> Result<(), GraphFailure> {
        while self.pending.len() > self.blocks_ahead() && self.settle_oldest(departures) {
            self.collect(ready)?;
        }
        Ok(())
    }

    /// Сколько блоков отправлено вперёд ответа, которого ждут.
    fn blocks_ahead(&self) -> usize {
        let settings = self.settings();
        let ahead = match self.listener.urgency {
            Urgency::File => settings.file.blocks_ahead,
            Urgency::Live => settings.live.blocks_ahead,
        };
        ahead as usize
    }

    /// Ждут ли ответа уже сейчас, а не потом: граф остановился на полпути.
    pub(in crate::audio) fn is_held(&self) -> bool {
        self.pending.len() > self.blocks_ahead()
    }

    /// Упёрся ли граф в общую отправку: следующему блоку нужен ответ на тот, что ещё не уехал.
    pub(in crate::audio) fn needs_departure(&mut self) -> bool {
        // Прошлая отправка могла вернуться: тогда сначала грузят следующее.
        self.advance();
        let convoy = &self.listener.convoy;
        let is_loading = |pending: &Pending| {
            let card = self.card.as_ref();
            card.is_some_and(|card| card.is_loading(pending.sending, convoy))
        };
        self.pending.len() >= self.blocks_ahead() && self.pending.front().is_some_and(is_loading)
    }

    /// Выбирает длину следующего блока. Прогрев идёт крупными: их никто не ждёт.
    fn plan_next(&mut self) {
        let settings = self.settings();
        let large = settings.file.block_frames;
        let is_heard = self.fed + i64::from(large) > self.start.heard_from;
        let wanted = if !self.is_live() {
            large
        } else if is_heard {
            settings.live.block_frames
        } else if self.outlet.is_heard_before(self.fed + i64::from(large)) {
            // Блок нужен соседу ниже, и видеокарта посчитает его по-настоящему: соседи по очереди долго ждать не должны.
            let slice = settings.live.warm_up_slice;
            let card = self.card.as_ref();
            let polite = card.and_then(|card| card.speed().frames_in(slice));
            polite.map_or(large, |frames| {
                frames.clamp(settings.live.block_frames.min(large), large)
            })
        } else {
            large
        };
        let before_entering = u32::try_from(self.enters_at - self.fed);
        let before_entering = before_entering.ok().filter(|frames| *frames > 0);
        let wanted = before_entering.map_or(wanted, |frames| wanted.min(frames));
        let wanted = wanted.min(self.timing.longest_block);
        self.next_frames = self.score.fitting_block(&self.timing, self.fed, wanted);
    }

    /// Формат и поколение блоков этого звучания.
    fn shape(&self) -> Block {
        Block {
            first_frame: self.fed,
            frames: self.next_frames,
            rate: self.score.rate(),
            layout: Layout::interleaved(self.format.channels),
            direction: Direction::Forward,
            generation: self.generation,
            onset: Onset::default(),
        }
    }

    /// Принимает набравшийся блок и отдаёт его видеокарте, если она до него дошла.
    fn send(&mut self) -> Result<(), GraphFailure> {
        let block = self.shape();
        let entry = &self.entry[..block.samples()];
        self.history.push(entry);
        let is_silent = entry.iter().all(|sample| *sample == 0.0);
        let need = if is_silent && self.sleeps() {
            Need::Asleep
        } else if self.is_live() && !self.outlet.is_heard(&block, self.timing.latency) {
            Need::Nobody
        } else {
            Need::Answer
        };
        self.silent_for = if is_silent {
            self.silent_for + u64::from(block.frames)
        } else {
            0
        };
        let sending = match (need, &mut self.card) {
            (Need::Asleep, _) => {
                self.rest(block.end());
                Sending::Nowhere
            }
            (Need::Nobody, _) | (Need::Answer, None) => Sending::Nowhere,
            (Need::Answer, Some(_)) if self.listener.urgency == Urgency::Live => Sending::Waiting,
            (Need::Answer, Some(card)) => {
                let entry = &self.entry[..block.samples()];
                card.send_for_file(&block, &self.score, entry, &self.listener.convoy)?
            }
        };
        self.entry.drain(..block.samples());
        self.fed = block.end();
        self.pending.push_back(Pending {
            block,
            sending,
            need,
        });
        self.advance();
        self.plan_next();
        Ok(())
    }

    /// Можно ли не считать блок с тишиной на входе. Файл считается весь: там важна и та тишина, что тише слышимой.
    fn sleeps(&self) -> bool {
        let rests_after = self
            .timing
            .tail
            .plus(Lasting::Frames(u64::from(self.timing.latency)));
        let is_waiting = |pending: &Pending| pending.sending == Sending::Waiting;
        self.is_live()
            && self.show.graph().checked().sleeps_on_silence()
            && !self.pending.iter().any(is_waiting)
            && rests_after
                .frames()
                .is_some_and(|frames| self.silent_for >= frames)
    }

    /// Засыпая, граф забывает всё, что помнил. Проснётся он не раньше отсчёта `until`.
    fn rest(&mut self, until: i64) {
        if let Some(card) = &mut self.card {
            card.sleep(until);
        }
        if let Some(standby) = &mut self.standby {
            standby.start_over();
        }
    }

    /// Раньше этого отсчёта вход забыт. Граф, который его не слышит, помнит всё.
    fn known_from(&self) -> i64 {
        if self.hears_entry() {
            self.history.places().start
        } else {
            i64::MIN
        }
    }

    /// Даёт видеокарте всё, что она сейчас может взять, и никого не ждёт.
    fn advance(&mut self) {
        if !self.is_live() {
            return;
        }
        let (shape, known_from) = (self.shape(), self.known_from());
        // На время погрузки видеокарту забирают: остальное о графе она в это время спрашивает.
        let Some(mut card) = self.card.take() else {
            return;
        };
        let mut pending = std::mem::take(&mut self.pending);
        let origin_before = |place: i64| {
            let from = place - self.depth_before(place).frames;
            self.card_origin(from.max(known_from).max(self.start.earliest), place)
        };
        let ground = Ground {
            score: &self.score,
            history: &self.history,
            shape,
            known_from,
            origin_before: &origin_before,
            snapshots: &self.snapshots,
            meter: self.show.graph().meter(),
        };
        let waiting = pending.iter_mut();
        let waiting = waiting.filter(|pending| pending.sending == Sending::Waiting);
        let waiting = waiting.map(|pending| (&pending.block, &mut pending.sending));
        card.advance(self.fed, waiting, ground, &self.listener);
        self.pending = pending;
        self.card = Some(card);
    }

    /// Доводит самый старый блок до видеокарты или решает, что она его не получит. `false` — дальше нужна общая
    /// отправка.
    fn settle_oldest(&mut self, departures: Departures) -> bool {
        loop {
            self.advance();
            let is_opening = !self.outlet.has_sounded();
            let is_alone = self.standby.is_none() || self.is_standby_silent;
            let (Some(card), Some(oldest)) = (&mut self.card, self.pending.front_mut()) else {
                return true;
            };
            if oldest.sending != Sending::Waiting {
                let is_loading = card.is_loading(oldest.sending, &self.listener.convoy);
                return departures == Departures::Own || !is_loading;
            }
            let wanted = Wanted {
                block: &oldest.block,
                is_opening,
                is_alone,
            };
            match card.outlook(wanted, &self.listener) {
                Outlook::Wait => {
                    let is_loading = card.is_loading(Sending::Waiting, &self.listener.convoy);
                    if departures == Departures::Shared && is_loading {
                        return false;
                    }
                    card.wait_for_progress(&self.listener);
                }
                Outlook::Short { from } => {
                    let place = oldest.block.first_frame;
                    let from = from.max(self.start.earliest).min(place);
                    let origin = self.card_origin(from, place);
                    if let Some(card) = &mut self.card {
                        card.open_short(origin, place, &self.listener);
                    }
                }
                Outlook::NotNow => {
                    oldest.sending = Sending::Nowhere;
                    return true;
                }
                Outlook::Missed => {
                    oldest.sending = Sending::Nowhere;
                    card.miss(&self.listener.convoy);
                    // Если отдыхать не велено, догонять он начнёт тут же.
                    self.advance();
                    return true;
                }
            }
        }
    }

    /// Забирает самый старый блок и дописывает его в `ready`.
    fn collect(&mut self, ready: &mut Vec<f32>) -> Result<(), GraphFailure> {
        let Some(pending) = self.pending.pop_front() else {
            return Ok(());
        };
        let mut before = Vec::new();
        let voice = self.hear(&pending, &mut before)?;
        self.clamp(&pending.block);
        let told = Told {
            block: &pending.block,
            voice,
            sound: &mut self.told,
            before: &before,
        };
        let sample_rate = self.format.sample_rate;
        let seam = frames_of(self.show.graph().settings().seam, sample_rate);
        self.outlet.deliver(told, self.timing.latency, seam, ready);
        Ok(())
    }

    /// На сколько отсчётов видеокарта отстала от звука.
    #[cfg(test)]
    pub(super) fn lag(&self) -> Option<i64> {
        self.card.as_ref().map(|card| card.lag(self.fed))
    }

    #[cfg(test)]
    pub(super) fn report(&self) -> super::GraphReport {
        self.show.graph().report()
    }

    #[cfg(test)]
    pub(super) fn refuse_next_block(&mut self) {
        if let Some(card) = &mut self.card {
            card.refuse_next_block();
        }
    }

    /// Видеокарта пропала посреди игры: тем же путём, каким об этом узнают от драйвера.
    #[cfg(test)]
    pub(super) fn lose_card(&mut self) {
        if let Some(card) = &mut self.card {
            card.give_up_for_good(gpu::GpuError::Lost("проверка".into()).into());
        }
    }
}
