//! Проигрыватель целиком на подставной звуковой карте. Она просит звук в темпе настоящей и
//! запоминает всё, что ей дали.
use super::*;
use crate::{
    playback::{Session, blank_picture, run_picture},
    test_support::{CANVAS, audio_clip, gpu, media, timeline},
};
use std::{
    collections::VecDeque,
    sync::{
        Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
};

pub(super) const RATE: u32 = 48_000;
/// Отсчётов карта просит за раз: около 5 мс.
const PERIOD: usize = 256;

#[derive(Default)]
struct CardState {
    /// Левый канал всего, что карта сыграла, на всех открытиях подряд.
    played: Mutex<Vec<f32>>,
    opened: AtomicUsize,
    /// Открытия до этого номера больше не просят звука, и ошибки от них не дождаться.
    frozen: AtomicUsize,
    /// Карту вынули: открыть её нельзя.
    is_unplugged: AtomicBool,
    /// Карта открывается, но звука не просит.
    is_deaf: AtomicBool,
    /// Ошибки, о которых карта сообщит при следующем вызове.
    troubles: Mutex<VecDeque<cpal::ErrorKind>>,
}

/// Подставная карта. Копии управляют одной и той же.
#[derive(Clone, Default)]
pub(super) struct StandCard(Arc<CardState>);

/// Поток подставной карты; закрывается вместе с ней, как у cpal.
pub(super) struct StandStream {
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
    pub(super) fn played(&self) -> Vec<f32> {
        self.0.played.lock().unwrap().clone()
    }

    pub(super) fn times_opened(&self) -> usize {
        self.0.opened.load(Ordering::Acquire)
    }

    pub(super) fn complain(&self, kind: cpal::ErrorKind) {
        self.0.troubles.lock().unwrap().push_back(kind);
    }

    /// Обо всех ли ошибках карта уже сообщила.
    pub(super) fn has_said_everything(&self) -> bool {
        self.0.troubles.lock().unwrap().is_empty()
    }

    /// Карты нет: открыть её нельзя.
    pub(super) fn take_away(&self) {
        self.0.is_unplugged.store(true, Ordering::Release);
    }

    /// Вынимает карту посреди игры.
    pub(super) fn unplug(&self) {
        self.take_away();
        self.complain(cpal::ErrorKind::DeviceNotAvailable);
    }

    /// Открытая сейчас карта зависает: звука не просит и ни на что не жалуется.
    pub(super) fn freeze(&self) {
        self.0.frozen.store(self.times_opened(), Ordering::Release);
    }

    /// Дальше карта открывается, но молчит.
    pub(super) fn go_deaf(&self) {
        self.0.is_deaf.store(true, Ordering::Release);
    }

    pub(super) fn plug_back(&self) {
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
        let CardCalls { mut sound, errors } = wire(CardShape {
            sample_rate: RATE,
            channels: 2,
        });
        let is_closed = Arc::new(AtomicBool::new(false));
        let (closed, state) = (is_closed.clone(), self.0.clone());
        let thread = std::thread::spawn(move || {
            let period = Duration::from_secs_f64(PERIOD as f64 / f64::from(RATE));
            let mut next = Instant::now();
            let mut output = [0.0; PERIOD * 2];
            while !closed.load(Ordering::Acquire) {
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
                    sound.fill(&mut output, Duration::from_millis(5));
                    let left = output.iter().step_by(2);
                    state.played.lock().unwrap().extend(left);
                }
                next += period;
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
pub(super) fn player_on(card: &StandCard, montage: Timeline) -> Player {
    let shared = Arc::new(Shared {
        session: Mutex::new(Session::new(Arc::new(montage), CANVAS)),
        changed: Condvar::new(),
    });
    let speakers = Arc::<Speakers>::default();
    let blank = blank_picture(&gpu()).unwrap();
    let picture = std::thread::spawn({
        let shared = shared.clone();
        move || run_picture(&shared, gpu(), &blank, &(Arc::new(|| {}) as _))
    });
    let sound = std::thread::spawn({
        let (shared, speakers, card) = (shared.clone(), speakers.clone(), card.clone());
        move || run_on(&card, &shared, &speakers)
    });
    Player {
        shared,
        speakers,
        threads: vec![picture, sound],
    }
}

/// Опрашивает проигрыватель, пока `done` не ответит.
#[track_caller]
pub(super) fn wait_for<T>(mut done: impl FnMut() -> Option<T>) -> T {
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
pub(super) fn ramp_montage() -> Timeline {
    let ramp = media(
        "stand-ramp.wav",
        "-f lavfi -i aevalsrc=t/10|t/10:s=48000:d=6 -c:a pcm_f32le",
    );
    let mut montage = timeline(Vec::new());
    montage.audio_clips = vec![audio_clip(1, ramp, 0.0, 6.0, 0.0)];
    montage
}
