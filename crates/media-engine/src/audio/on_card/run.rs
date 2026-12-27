//! Граф, который сейчас звучит: режет вход на блоки, отдаёт их видеокарте и склеивает ответы.
//!
//! Поток звука не реального времени и работает с запасом, поэтому ждать блок до его срока он может, а дольше —
//! нет. Опоздавший блок считает процессорный эталон с того же состояния. Эталона нет — действует политика из
//! настроек. Для файла сроков нет: там любой пропуск — ошибка.
use super::{
    card::{CardSide, Offer, Sending},
    failure::{FaultReason, GraphFailure, NodeFault},
    history::History,
    line::{CardLine, PassRoute},
    listener::{Listener, Urgency},
    outlet::{Outlet, Told, Voice},
    places::sample_rate,
    settings::{GraphSettings, LatePolicy, SHORTEST_BLOCK, frames_of},
    standby::{Deadline, Standby},
    workshop::TrackGraph,
};
use crate::timeline::AudioFormat;
use sound::{Block, Direction, Generation, Lasting, Layout, PlayedScore, Timing, TimingRequest};
use std::{collections::VecDeque, time::Instant};

/// Блок, ответа на который ещё не забрали.
struct Pending {
    block: Block,
    sending: Sending,
    is_asleep: bool,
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
    /// Прогрев, под который занята память.
    remembers: u32,
    /// Вход, которого ещё не набралось на блок. Первый его отсчёт — `fed`.
    entry: Vec<f32>,
    fed: i64,
    /// Длина следующего блока.
    next_frames: u32,
    pending: VecDeque<Pending>,
    generation: Generation,
    /// Сколько отсчётов подряд на входе тишина.
    silent_for: u64,
    told: Vec<f32>,
    outlet: Outlet,
    /// Новая версия графа не завелась: играет прежняя, а причину ещё не назвали.
    refused: Option<TrackGraph>,
    complaint: Option<GraphFailure>,
    /// О потере видеокарты или поломке узла уже сказано.
    has_complained: bool,
}

/// Время графа для этой партитуры.
fn measure(
    show: &TrackGraph,
    score: &PlayedScore,
    format: AudioFormat,
) -> Result<Timing, GraphFailure> {
    let request = TimingRequest {
        rate: score.rate(),
        channels: format.channels.max(1),
        shortest_block: SHORTEST_BLOCK,
        quiet: show.graph().settings().quiet(),
        peaks: &|key, knob| score.peak(key, knob),
    };
    Ok(Timing::measure(show.graph().checked(), &request)?)
}

fn played(show: &TrackGraph, format: AudioFormat) -> PlayedScore {
    PlayedScore::new(
        show.graph().checked(),
        show.score(),
        sample_rate(format.sample_rate),
        show.graph().settings().quiet(),
    )
}

impl TrackGraph {
    /// Задержка, прогрев и хвост графа в этом формате. На дорожке задержка уже вычтена: граф читает вход вперёд и отдаёт
    /// каждый отсчёт на своём месте. Знать её нужно тому, кто читать вперёд не может, — живому входу, а хвост — тому, кто
    /// решает, где кончается звук.
    pub fn timing(&self, format: AudioFormat) -> Result<Timing, GraphFailure> {
        measure(self, &played(self, format), format)
    }

    /// Какой проход какие места буферов читает и пишет, если играть граф в этом формате: фактический путь звука
    /// от входа до выхода. Пусто, если граф считает процессор. Память под граф занимается на время вопроса.
    pub fn route(&self, format: AudioFormat) -> Result<Vec<PassRoute>, GraphFailure> {
        let Some(card) = self.graph().card() else {
            return Ok(Vec::new());
        };
        let timing = measure(self, &played(self, format), format)?;
        let channels = format.channels.max(1);
        let line = CardLine::new(self.graph(), card, timing, channels)?;
        Ok(line.route(card))
    }
}

/// Сколько отсчётов входа до нужного места восстанавливают состояние графа. Вживую больше предела из настроек не
/// прогревают: ждать этого пришлось бы человеку.
fn catch_up_of(timing: &Timing, settings: &GraphSettings, urgency: Urgency, rate: u32) -> CatchUp {
    let needed = timing
        .warm_up
        .plus(Lasting::Frames(u64::from(timing.latency)));
    let limit = u64::from(frames_of(settings.longest_catch_up, rate));
    let needed = needed.frames();
    let is_exact = needed.is_some_and(|frames| frames <= limit);
    CatchUp {
        frames: needed.map_or(limit, |frames| frames.min(limit)) as u32,
        is_exact,
        before_start: match (urgency, timing.warm_up.frames()) {
            (Urgency::File, Some(frames)) => i64::try_from(frames).unwrap_or(i64::MAX),
            // Прогрев без конца — это прогрев с самого начала проекта.
            (Urgency::File, None) => i64::MAX,
            (Urgency::Live, frames) => frames.unwrap_or(limit).min(limit) as i64,
        },
    }
}

/// Столько блоков входа помнят сверх нужного: отставшая видеокарта догоняет не за один раз, а вход идёт дальше.
/// Не хватило — попытка повторится, звук тем временем ведёт запасной путь.
const RETURNING_BLOCKS: usize = 3;

#[derive(Clone, Copy)]
struct CatchUp {
    /// Столько входа помнят, чтобы подхватить звук посреди игры.
    frames: u32,
    /// Хватает ли этого, чтобы состояние стало тем же самым.
    is_exact: bool,
    /// Столько входа читают перед пуском.
    before_start: i64,
}

impl GraphRun {
    /// Занимает всю память графа: дальше блоки её не просят. Видеокарта отказала — человек всё равно услышит то, что
    /// велят настройки: эталон или объявленную политику. Файлу такая замена не годится.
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
        let catch_up = catch_up_of(&timing, settings, urgency, format.sample_rate);
        let standby = || Standby::new(graph, &timing, channels, catch_up.frames);
        let card = CardSide::open(graph, &timing, channels, catch_up.frames);
        let mut complaint = None;
        let (card, standby) = match (card, urgency) {
            (Some(Ok(card)), Urgency::File) => (Some(card), None),
            (Some(Err(failure)), Urgency::File) => return Err(failure),
            // Эталон, которому не хватит прогрева, подхватил бы другой звук: тогда честнее политика.
            (Some(Ok(card)), Urgency::Live) => {
                (Some(card), catch_up.is_exact.then(standby).flatten())
            }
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
        let room = if is_remembered {
            catch_up.frames as usize + (ahead + 1 + RETURNING_BLOCKS) * longest
        } else {
            0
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
            remembers: catch_up.frames,
            entry: Vec::with_capacity(2 * longest * channels),
            fed: 0,
            next_frames: 0,
            pending: VecDeque::with_capacity(ahead + 1),
            generation: Generation::default(),
            silent_for: 0,
            told: Vec::with_capacity(longest * channels),
            outlet: Outlet::new(channels),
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
                (self.show, self.score, self.timing) = (show.clone(), score, timing);
                return Ok(self);
            }
        }
        Self::new(show, format, listener)
    }

    /// Хватит ли занятой памяти, если у графа станет такое время.
    fn has_room_for(&self, timing: &Timing) -> bool {
        let rate = self.format.sample_rate;
        let catch_up = catch_up_of(timing, &self.settings(), self.listener.urgency, rate);
        timing.steps == self.timing.steps
            && timing.longest_block == self.timing.longest_block
            && catch_up.frames <= self.remembers
            && (catch_up.is_exact || self.standby.is_none())
    }

    fn settings(&self) -> GraphSettings {
        *self.show.graph().settings()
    }

    fn channels(&self) -> usize {
        usize::from(self.format.channels.max(1))
    }

    /// Сколько отсчётов входа прочитать до места пуска, чтобы граф звучал как после сплошной игры.
    pub(in crate::audio) fn warm_up(&self) -> i64 {
        let rate = self.format.sample_rate;
        catch_up_of(&self.timing, &self.settings(), self.listener.urgency, rate).before_start
    }

    /// На сколько отсчётов граф читает вход вперёд своего ответа.
    pub(in crate::audio) fn reads_ahead(&self) -> usize {
        let settings = self.settings();
        let ahead = settings.live.blocks_ahead.max(settings.file.blocks_ahead) as usize;
        // Кроме отправленных вперёд есть блок, которого ждут, и блок, который ещё набирается.
        self.timing.latency as usize + (ahead + 2) * settings.longest_block() as usize
    }

    /// Начинает звучание заново: первым придёт отсчёт входа `from`, а слышно станет с `heard_from`. Блоки,
    /// которые ещё у видеокарты, принадлежат прошлому поколению, и их никто не услышит.
    pub(in crate::audio) fn begin(&mut self, from: i64, heard_from: i64) {
        self.throw_away();
        self.generation = self.generation.next();
        self.score = played(&self.show, self.format);
        self.entry.clear();
        self.fed = from;
        self.history.start_over(from);
        self.silent_for = 0;
        self.outlet.start_over(from, heard_from);
        if let Some(standby) = &mut self.standby {
            standby.start_over();
        }
        if let Some(card) = &mut self.card {
            card.start_over(&self.listener.convoy);
        }
        self.plan_next();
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
                let kept_from = self.history.places().start - i64::from(timing.latency);
                self.score = score.after(&self.score, self.fed, glide, kept_from);
                self.timing = timing;
                self.show = show.clone();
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
        let from = heard_from.saturating_sub(next.warm_up());
        let from = from.max(known.start).min(heard_from);
        next.generation = self.generation.next();
        next.begin(from, heard_from);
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
        if let Some(card) = &mut self.card {
            card.work_for(self.listener.work.trace());
        }
        self.entry.extend_from_slice(sound);
        let ahead = self.blocks_ahead();
        while self.entry.len() >= self.next_frames as usize * self.channels() {
            self.send()?;
            while self.pending.len() > ahead {
                self.collect(ready)?;
            }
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

    /// Упёрся ли граф в общую отправку: следующему блоку нужен ответ на тот, что ещё не уехал.
    pub(in crate::audio) fn needs_departure(&self) -> bool {
        let oldest = self.pending.front();
        let is_loading = |pending: &Pending| {
            let card = self.card.as_ref();
            card.is_some_and(|card| card.is_loading(pending.sending))
        };
        self.pending.len() >= self.blocks_ahead() && oldest.is_some_and(is_loading)
    }

    /// Выбирает длину следующего блока. Прогрев идёт крупными: их никто не ждёт.
    fn plan_next(&mut self) {
        let settings = self.settings();
        let large = settings.file.block_frames;
        let is_warm_up = !self.outlet.is_heard_before(self.fed + i64::from(large));
        let wanted = match self.listener.urgency {
            Urgency::Live if !is_warm_up => settings.live.block_frames,
            _ => large,
        };
        let wanted = wanted.min(self.timing.longest_block);
        self.next_frames = self.score.fitting_block(&self.timing, self.fed, wanted);
    }

    /// Грузит набравшийся блок.
    fn send(&mut self) -> Result<(), GraphFailure> {
        let block = Block {
            first_frame: self.fed,
            frames: self.next_frames,
            rate: self.score.rate(),
            layout: Layout::interleaved(self.format.channels),
            direction: Direction::Forward,
            generation: self.generation,
        };
        let entry = &self.entry[..block.samples()];
        self.history.push(entry);
        let is_silent = entry.iter().all(|sample| *sample == 0.0);
        let is_asleep = is_silent && self.sleeps();
        self.silent_for = if is_silent {
            self.silent_for + u64::from(block.frames)
        } else {
            0
        };
        let sending = if is_asleep {
            self.rest();
            Sending::Nowhere
        } else {
            self.send_to_card(&block)?
        };
        self.entry.drain(..block.samples());
        self.fed = block.end();
        self.pending.push_back(Pending {
            block,
            sending,
            is_asleep,
        });
        self.plan_next();
        Ok(())
    }

    /// Можно ли не считать блок с тишиной на входе. Файл считается весь: там важна и та тишина, что тише слышимой.
    fn sleeps(&self) -> bool {
        let rests_after = self
            .timing
            .tail
            .plus(Lasting::Frames(u64::from(self.timing.latency)));
        self.listener.urgency == Urgency::Live
            && self.show.graph().checked().sleeps_on_silence()
            && rests_after
                .frames()
                .is_some_and(|frames| self.silent_for >= frames)
    }

    /// Засыпая, граф забывает всё, что помнил.
    fn rest(&mut self) {
        if let Some(card) = &mut self.card {
            card.forget_sound();
        }
        if let Some(standby) = &mut self.standby {
            standby.start_over();
        }
    }

    fn send_to_card(&mut self, block: &Block) -> Result<Sending, GraphFailure> {
        let is_warm_up = !self.outlet.is_heard(block, self.timing.latency);
        let Some(card) = &mut self.card else {
            return Ok(Sending::Nowhere);
        };
        let entry = &self.entry[..block.samples()];
        match self.listener.urgency {
            Urgency::File => card.send_for_file(block, &self.score, entry, &self.listener.convoy),
            Urgency::Live => {
                let is_idle = !self.pending.iter().any(|pending| pending.sending.is_sent());
                let offer = Offer {
                    block,
                    score: &self.score,
                    entry,
                    is_warm_up,
                    history: is_idle.then_some(&self.history),
                };
                Ok(card.send_live(offer, &self.listener))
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

    /// Кладёт ответ блока в `told`, а в `before` — отсчёт того же источника прямо перед блоком, если он известен.
    fn hear(&mut self, pending: &Pending, before: &mut Vec<f32>) -> Result<Voice, GraphFailure> {
        let block = &pending.block;
        if pending.is_asleep {
            self.keep_silent(block, before);
            return Ok(Voice::Asleep);
        }
        if self.hear_card(pending, before)? {
            return Ok(Voice::Card(block.generation));
        }
        let is_live = self.listener.urgency == Urgency::Live;
        if is_live && !self.outlet.is_heard(block, self.timing.latency) {
            // Прогрев эталон сделает сам, когда понадобится, и только нужный.
            self.keep_silent(block, before);
            return Ok(Voice::Skipped);
        }
        if self.hear_reference(block, before) {
            return Ok(Voice::Reference(block.generation));
        }
        self.follow_policy(block, before);
        self.show
            .graph()
            .meter()
            .nobody_answered(block, self.listener.work.trace());
        Ok(Voice::Policy)
    }

    fn keep_silent(&mut self, block: &Block, before: &mut Vec<f32>) {
        self.told.clear();
        self.told.resize(block.samples(), 0.0);
        before.clear();
        before.resize(self.channels(), 0.0);
    }

    /// Забирает блок у видеокарты. Отвечает, получен ли он. Отказ для файла — ошибка, а для живого звука — повод
    /// больше её не звать и один раз назвать причину.
    fn hear_card(
        &mut self,
        pending: &Pending,
        before: &mut Vec<f32>,
    ) -> Result<bool, GraphFailure> {
        let (block, channels) = (&pending.block, self.channels());
        let Some(card) = &mut self.card else {
            return Ok(false);
        };
        before.resize(channels, 0.0);
        let is_heard = match self.listener.urgency {
            Urgency::File => {
                card.take_for_file(
                    block,
                    pending.sending,
                    &self.listener.convoy,
                    &mut self.told,
                )?;
                true
            }
            Urgency::Live => card.take_live(
                block,
                pending.sending,
                &self.listener,
                &mut self.told,
                before,
            ),
        };
        if is_heard && self.told.iter().all(|sample| sample.is_finite()) {
            return Ok(true);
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
        Ok(false)
    }

    /// Считает блок эталоном. Отвечает, вышло ли: у графа его может не быть, а у того, что есть, — не хватить времени.
    fn hear_reference(&mut self, block: &Block, before: &mut Vec<f32>) -> bool {
        let Some(standby) = &mut self.standby else {
            return false;
        };
        let graph = self.show.graph();
        let deadline = match self.listener.urgency {
            Urgency::File => Deadline::None,
            Urgency::Live => Deadline::Stock {
                allowance: &self.listener.allowance,
                pace: &graph.settings().live,
            },
        };
        let began = Instant::now();
        let is_done = standby.answer(block, &self.score, &self.history, &mut self.told, deadline);
        if self.listener.urgency == Urgency::Live {
            graph.meter().reference_took(began.elapsed());
        }
        if !is_done {
            return false;
        }
        before.clear();
        before.extend_from_slice(standby.before());
        standby.keep_last(&self.told);
        graph
            .meter()
            .reference_answered(block, self.listener.work.trace());
        true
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
    fn clamp(&mut self, block: &Block) {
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
