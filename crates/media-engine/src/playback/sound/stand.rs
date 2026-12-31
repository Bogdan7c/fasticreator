//! Проигрыватель целиком на подставной звуковой карте. Она просит звук в темпе настоящей и
//! запоминает всё, что ей дали. Есть только в проверках: звук человека они не трогают.
#![allow(clippy::unwrap_used)]
use super::{
    card::{CardCalls, CardHost, CardShape},
    run_on,
};
use crate::{
    error::{EngineError, Result},
    playback::{Player, Wake},
    test_support::{CANVAS, audio_clip, gpu, media, timeline},
    timeline::Timeline,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Ответ подставной карты, которой нет.
pub(super) const NO_CARD: &str = "карту вынули";
pub const RATE: u32 = 48_000;
/// Отсчётов карта просит за раз: около 5 мс.
const PERIOD: usize = 256;
/// Через столько после вызова звучит то, что карта взяла.
pub const LATENCY: Duration = Duration::from_millis(5);

/// Один вызов карты: когда он был и что в нём прозвучало слева.
#[derive(Clone, Debug)]
pub struct CardCall {
    pub at: Instant,
    pub left: Vec<f32>,
}

struct CardState {
    /// Всё, что карта сыграла, на всех открытиях подряд.
    calls: Mutex<VecDeque<CardCall>>,
    /// Старше этого сыгранное забывают. `None` — помнят всё.
    remembers: Mutex<Option<Duration>>,
    /// Частота, которую карта выбирает при открытии: частоту монтажа она не слушает.
    rate: AtomicU32,
    /// На сколько миллионных долей её часы спешат против системных.
    haste: AtomicI64,
    opened: AtomicUsize,
    /// Открытия до этого номера больше не просят звука, и ошибки от них не дождаться.
    frozen: AtomicUsize,
    /// Карту вынули: открыть её нельзя.
    is_unplugged: AtomicBool,
    /// Карта открывается, но звука не просит.
    is_deaf: AtomicBool,
    /// Один раз замолчать на столько и продолжить с того же места, как при замершей машине.
    stall: Mutex<Option<Duration>>,
    /// На сколько дольше обычного звук идёт до динамика.
    extra_delay: Mutex<Duration>,
    /// Ошибки, о которых карта сообщит при следующем вызове.
    troubles: Mutex<VecDeque<cpal::ErrorKind>>,
}

impl Default for CardState {
    fn default() -> Self {
        Self {
            calls: Mutex::default(),
            remembers: Mutex::default(),
            rate: AtomicU32::new(RATE),
            haste: AtomicI64::default(),
            opened: AtomicUsize::default(),
            frozen: AtomicUsize::default(),
            is_unplugged: AtomicBool::default(),
            is_deaf: AtomicBool::default(),
            stall: Mutex::default(),
            extra_delay: Mutex::default(),
            troubles: Mutex::default(),
        }
    }
}

impl CardState {
    fn remember(&self, call: CardCall) {
        let mut calls = self.calls.lock().unwrap();
        let now = call.at;
        calls.push_back(call);
        if let Some(length) = *self.remembers.lock().unwrap() {
            let is_old = |call: &CardCall| now.duration_since(call.at) > length;
            while calls.front().is_some_and(is_old) {
                calls.pop_front();
            }
        }
    }

    /// Сколько проходит между вызовами карты такой частоты, если её часы идут по-своему.
    fn period(&self, sample_rate: u32) -> Duration {
        let haste = 1.0 + self.haste.load(Ordering::Acquire) as f64 / 1e6;
        Duration::from_secs_f64(PERIOD as f64 / f64::from(sample_rate) / haste)
    }
}

/// Подставная карта. Копии управляют одной и той же.
#[derive(Clone, Default)]
pub struct StandCard(Arc<CardState>);

/// Поток подставной карты; закрывается вместе с ней, как у cpal.
pub struct StandStream {
    is_closed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for StandStream {
    fn drop(&mut self) {
        self.is_closed.store(true, Ordering::Release);
        self.thread.take().map(JoinHandle::join);
    }
}

impl StandCard {
    /// Левый канал всего, что карта помнит.
    pub fn played(&self) -> Vec<f32> {
        let calls = self.0.calls.lock().unwrap();
        calls.iter().flat_map(|call| &call.left).copied().collect()
    }

    /// Вызовы не раньше этого мига, по порядку.
    pub fn calls_since(&self, at: Instant) -> Vec<CardCall> {
        let calls = self.0.calls.lock().unwrap();
        let recent = calls.iter().filter(|call| call.at >= at);
        recent.cloned().collect()
    }

    /// Дальше карта помнит только последнее: долгий прогон иначе занял бы всю память.
    pub fn remember_only(&self, length: Duration) {
        *self.0.remembers.lock().unwrap() = Some(length);
    }

    /// Со следующего открытия частота карты такая, что бы ни просил монтаж.
    pub fn choose_rate(&self, hertz: u32) {
        self.0.rate.store(hertz, Ordering::Release);
    }

    /// Дальше часы карты спешат на столько миллионных долей: у настоящей свой кварц. Меньше нуля — отстают.
    pub fn run_fast_by(&self, parts_per_million: i64) {
        self.0.haste.store(parts_per_million, Ordering::Release);
    }

    pub fn times_opened(&self) -> usize {
        self.0.opened.load(Ordering::Acquire)
    }

    pub fn complain(&self, kind: cpal::ErrorKind) {
        self.0.troubles.lock().unwrap().push_back(kind);
    }

    /// Обо всех ли ошибках карта уже сообщила.
    pub fn has_said_everything(&self) -> bool {
        self.0.troubles.lock().unwrap().is_empty()
    }

    /// Карты нет: открыть её нельзя.
    pub fn take_away(&self) {
        self.0.is_unplugged.store(true, Ordering::Release);
    }

    /// Вынимает карту посреди игры.
    pub fn unplug(&self) {
        self.take_away();
        self.complain(cpal::ErrorKind::DeviceNotAvailable);
    }

    /// Открытая сейчас карта зависает: звука не просит и ни на что не жалуется.
    pub fn freeze(&self) {
        self.0.frozen.store(self.times_opened(), Ordering::Release);
    }

    /// Открытая карта один раз перестаёт просить звук на `during` и продолжает, не наверстывая.
    pub fn stall(&self, during: Duration) {
        *self.0.stall.lock().unwrap() = Some(during);
    }

    /// Дальше звук идёт до динамика дольше обычного на столько. Стал ближе — часы разом уходят вперёд, как у карты, выбросившей свой буфер.
    pub fn delay_by(&self, extra: Duration) {
        *self.0.extra_delay.lock().unwrap() = extra;
    }

    /// Дальше карта открывается, но молчит.
    pub fn go_deaf(&self) {
        self.0.is_deaf.store(true, Ordering::Release);
    }

    pub fn plug_back(&self) {
        self.0.is_unplugged.store(false, Ordering::Release);
    }
}

impl CardHost for StandCard {
    type Stream = StandStream;

    fn open(
        &self,
        _preferred_rate: u32,
        wire: impl FnOnce(CardShape) -> CardCalls,
    ) -> Result<StandStream> {
        let number = self.0.opened.fetch_add(1, Ordering::AcqRel) + 1;
        if self.0.is_unplugged.load(Ordering::Acquire) {
            return Err(EngineError::AudioDevice(NO_CARD.into()));
        }
        let sample_rate = self.0.rate.load(Ordering::Acquire);
        let CardCalls { mut sound, errors } = wire(CardShape {
            sample_rate,
            channels: 2,
        });
        let is_closed = Arc::new(AtomicBool::new(false));
        let (closed, state) = (is_closed.clone(), self.0.clone());
        let thread = std::thread::spawn(move || {
            let mut next = Instant::now();
            let mut output = [0.0; PERIOD * 2];
            while !closed.load(Ordering::Acquire) {
                let stall = state.stall.lock().unwrap().take();
                if let Some(stall) = stall {
                    std::thread::sleep(stall);
                    next = Instant::now();
                }
                let mut troubles = state.troubles.lock().unwrap();
                let trouble = troubles.front().copied();
                if let Some(kind) = trouble {
                    errors.accept(&cpal::Error::new(kind));
                    // Снимаем с очереди только принятую: по очереди видно, что карта всё сказала.
                    troubles.pop_front();
                    // После такой ошибки поток cpal заканчивается.
                    if kind == cpal::ErrorKind::DeviceNotAvailable {
                        return;
                    }
                }
                drop(troubles);
                let is_frozen = number <= state.frozen.load(Ordering::Acquire);
                if !is_frozen && !state.is_deaf.load(Ordering::Acquire) {
                    let extra = *state.extra_delay.lock().unwrap();
                    let at = Instant::now();
                    sound.fill(&mut output, LATENCY + extra);
                    let left = output.iter().step_by(2).copied().collect();
                    state.remember(CardCall { at, left });
                }
                next += state.period(sample_rate);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Ok(StandStream {
            is_closed,
            thread: Some(thread),
        })
    }
}

/// Проигрыватель, у которого всё настоящее, кроме карты.
pub fn player_on(card: &StandCard, montage: Timeline) -> Player {
    player_of(card, gpu(), montage, Arc::new(|| {}))
}

/// То же на своей видеокарте. `wake` проигрыватель зовёт, когда есть новый кадр.
pub fn player_of(card: &StandCard, gpu: gpu::Gpu, montage: Timeline, wake: Wake) -> Player {
    let card = card.clone();
    Player::with_sound(
        gpu,
        Arc::new(montage),
        CANVAS,
        wake,
        move |shared, speakers| {
            run_on(&card, shared, &speakers);
        },
    )
    .unwrap()
}

/// Дожидается кадра, забирает его, как окно, и тут же не пускает потоки проигрывателя дальше: так выглядит поток, которому
/// система не даёт процессора. Место впрок есть, а рисовать и сводить некому.
#[track_caller]
pub fn take_a_frame_and_hold(player: &Player, during: Duration) {
    wait_for(|| {
        let mut session = player.shared.lock();
        session.take_picture(Instant::now())?;
        std::thread::sleep(during);
        Some(())
    });
}

/// Опрашивает проигрыватель, пока `done` не ответит.
#[track_caller]
pub fn wait_for<T>(mut done: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = done() {
            return result;
        }
        assert!(Instant::now() < deadline, "не дождались");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Громкость растёт на 0,1 в секунду: по значению виден момент монтажа.
pub fn ramp_montage() -> Timeline {
    let ramp = media(
        "stand-ramp.wav",
        "-f lavfi -i aevalsrc=t/10|t/10:s=48000:d=6 -c:a pcm_f32le",
    );
    let mut montage = timeline(Vec::new());
    montage.audio_clips = vec![audio_clip(1, ramp, 0.0, 6.0, 0.0)];
    montage
}
