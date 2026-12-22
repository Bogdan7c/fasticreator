//! Работник, который слушает нужные участки в фоне.
//!
//! Он читает звук и раскладывает его по очереди, а сеть сама берёт оттуда следующий кусок, как
//! только у неё освобождается место. Поэтому видеокарта не ждёт диска, а смена заказа видна
//! сразу.
use super::{
    Listener, Reach, SpeechNeed, Spoken, Transcripts,
    section::{Piece, Section},
    shelf::TextFolder,
};
use crate::{
    error::EngineError,
    time::{MediaRange, MediaTime},
};
use neural::{
    Neural, Ticket, Urgency,
    speech::{Dictation, Heard, Transcribe},
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Duration,
};

/// Столько кусков лежит наготове: сеть ведёт четыре сразу.
const READY_PIECES: usize = 4;
/// Как часто проверять, не закончила ли сеть.
const CHECK: Duration = Duration::from_millis(30);

/// Как идёт распознавание заказа.
#[derive(Clone, Debug, PartialEq)]
pub enum SpeechProgress {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready,
    /// Готовое с диска взято, но это не всё: остального ещё никто не слушал.
    Missing,
    Failed(EngineError),
}

/// Участок одного файла.
type Place = (PathBuf, Section);

struct Order {
    listener: Listener,
    needs: Vec<SpeechNeed>,
    reach: Reach,
    /// Нужные участки: сначала те, что ближе к курсору.
    places: Vec<Place>,
}

/// Кусок в очереди к сети.
struct Queued {
    place: Place,
    piece: Piece,
}

/// Участок, который слушают сейчас.
struct Open {
    pieces: usize,
    taken: usize,
    heard: usize,
    spoken: Vec<Spoken>,
}

#[derive(Default)]
struct State {
    order: Option<Order>,
    /// Меняется вместе с моделью: по ней задание узнаёт, что его ответов больше не ждут.
    epoch: u64,
    transcripts: Transcripts,
    ready: HashSet<Place>,
    /// Участки, которых нет на диске, а слушать их не просили.
    missing: HashSet<Place>,
    open: HashMap<Place, Open>,
    queue: VecDeque<Queued>,
    /// Участки, дослушанные до конца, но ещё не записанные на диск.
    finished: Vec<Place>,
    /// Файлы, с которыми не вышло.
    failed: HashMap<PathBuf, EngineError>,
    /// Сама модель не работает: слушать дальше нечем.
    broken: Option<EngineError>,
    is_closed: bool,
}

impl State {
    /// Забывает всё, что связано с прежней моделью.
    fn start_over(&mut self) {
        self.transcripts = Transcripts::default();
        self.ready.clear();
        self.finished.clear();
        self.abandon();
    }

    /// Бросает недослушанное. Готовые тексты остаются.
    fn abandon(&mut self) {
        self.epoch += 1;
        self.open.clear();
        self.queue.clear();
    }

    /// Первый нужный участок, за который ещё не брались.
    fn next(&self) -> Option<Place> {
        let mut places = self.order.iter().flat_map(|order| &order.places);
        let is_new = |place: &&Place| {
            !self.ready.contains(*place)
                && !self.open.contains_key(*place)
                && !self.missing.contains(*place)
                && !self.failed.contains_key(&place.0)
        };
        places.find(is_new).cloned()
    }

    fn progress(&self) -> Option<SpeechProgress> {
        let order = self.order.as_ref()?;
        let failed = self.failed.iter();
        let mut failed =
            failed.filter(|(source, _)| order.needs.iter().any(|need| need.source == **source));
        if let Some(error) = self
            .broken
            .as_ref()
            .or_else(|| failed.next().map(|(_, error)| error))
        {
            return Some(SpeechProgress::Failed(error.clone()));
        }
        let is_settled = |place| self.ready.contains(place) || self.missing.contains(place);
        if order.places.iter().all(is_settled) {
            let has_missing = order
                .places
                .iter()
                .any(|place| self.missing.contains(place));
            return Some(if has_missing {
                SpeechProgress::Missing
            } else {
                SpeechProgress::Ready
            });
        }
        let done: f32 = order
            .places
            .iter()
            .map(|place| match self.open.get(place) {
                _ if self.ready.contains(place) => 1.0,
                Some(open) => open.heard as f32 / open.pieces as f32,
                None => 0.0,
            })
            .sum();
        Some(SpeechProgress::Working(done / order.places.len() as f32))
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    on_change: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Каждая правка под замком завершена: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Слушает речь монтажа в своём потоке. Окно говорит, что нужно, и спрашивает, что уже слышно.
pub struct Transcriber {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Transcriber {
    /// `on_change` зовётся с чужих потоков, когда появился новый текст или что-то не вышло.
    pub fn start(
        neural: Neural,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            on_change: Box::new(on_change),
        });
        let known = shared.clone();
        let worker = std::thread::Builder::new()
            .name("transcriber".into())
            .spawn(move || Worker::new(known, neural).run())?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    /// Говорит, что нужно теперь; прежние просьбы забываются. Уже услышанное остаётся, пока не
    /// сменится модель. После неудачи заказ, даже прежний, пробует снова.
    pub fn want(&self, listener: Listener, needs: Vec<SpeechNeed>, reach: Reach) {
        let mut state = self.shared.lock();
        let previous = state.order.as_ref();
        let is_known = previous.is_some_and(|order| {
            order.listener == listener && order.needs == needs && order.reach == reach
        });
        if is_known && state.failed.is_empty() && state.broken.is_none() {
            return;
        }
        if previous.is_none_or(|order| order.listener != listener) {
            state.start_over();
        } else if previous.is_some_and(|order| order.reach != reach) {
            // Ответ, начатый при прежних правилах, приняли бы за новый.
            state.abandon();
        }
        let places = places_of(&needs);
        // Участки, до которых сеть не дошла, встают в очередь заново, уже в новом порядке.
        state.open.retain(|_, open| open.taken > 0);
        let State { open, queue, .. } = &mut *state;
        queue.retain(|queued| open.contains_key(&queued.place));
        state.failed.clear();
        state.missing.clear();
        state.broken = None;
        state.order = Some(Order {
            listener,
            needs,
            reach,
            places,
        });
        self.shared.changed.notify_all();
    }

    /// Текст больше не нужен: работа останавливается на полуслове.
    pub fn stop(&self) {
        let mut state = self.shared.lock();
        if state.order.take().is_some() {
            state.start_over();
            self.shared.changed.notify_all();
        }
    }

    pub fn transcripts(&self) -> Transcripts {
        self.shared.lock().transcripts.clone()
    }

    /// `None`: ничего не заказано.
    pub fn progress(&self) -> Option<SpeechProgress> {
        self.shared.lock().progress()
    }
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        self.shared.lock().is_closed = true;
        self.shared.changed.notify_all();
        let worker = self.worker.take();
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток распознавания речи закончился паникой");
        }
    }
}

/// Нужные участки без повторов: по очереди первый участок каждого отрезка, потом второй.
/// Отрезки заказчик уже поставил от курсора к краям.
fn places_of(needs: &[SpeechNeed]) -> Vec<Place> {
    let sections: Vec<_> = needs
        .iter()
        .map(|need| Section::between(MediaRange::new(need.start, need.end), need.focus))
        .collect();
    let longest = sections.iter().map(Vec::len).max().unwrap_or(0);
    let mut seen = HashSet::new();
    (0..longest)
        .flat_map(|turn| needs.iter().zip(&sections).map(move |both| (turn, both)))
        .filter_map(|(turn, (need, sections))| Some((need.source.clone(), *sections.get(turn)?)))
        .filter(|place| seen.insert(place.clone()))
        .collect()
}

/// Чем работнику заняться.
enum Task {
    Save(Place),
    Prepare(Place),
    Listen,
    Look,
    Close,
}

struct Worker {
    shared: Arc<Shared>,
    neural: Neural,
    /// Идущее задание и модель, для которой его начали.
    ticket: Option<(Ticket<()>, u64)>,
}

impl Worker {
    const fn new(shared: Arc<Shared>, neural: Neural) -> Self {
        Self {
            shared,
            neural,
            ticket: None,
        }
    }

    fn run(mut self) {
        loop {
            match self.next_task() {
                Task::Save(place) => self.save(&place),
                Task::Prepare(place) => self.prepare(place),
                Task::Listen => self.listen(),
                Task::Look => self.look(),
                Task::Close => return,
            }
        }
    }

    fn next_task(&mut self) -> Task {
        let shared = self.shared.clone();
        let mut state = shared.lock();
        loop {
            if state.is_closed {
                return Task::Close;
            }
            if self
                .ticket
                .as_ref()
                .is_some_and(|(_, epoch)| *epoch != state.epoch)
            {
                // Брошенная квитанция останавливает сеть.
                self.ticket = None;
            }
            if let Some(place) = state.finished.pop() {
                return Task::Save(place);
            }
            let is_working = state.order.is_some() && state.broken.is_none();
            if is_working {
                if state.queue.len() < READY_PIECES
                    && let Some(place) = state.next()
                {
                    return Task::Prepare(place);
                }
                if self.ticket.is_none() && !state.queue.is_empty() {
                    return Task::Listen;
                }
            }
            if self.ticket.is_some() {
                let waited = shared.changed.wait_timeout(state, CHECK);
                drop(waited.unwrap_or_else(PoisonError::into_inner));
                return Task::Look;
            }
            let waited = shared.changed.wait(state);
            state = waited.unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Достаёт участок с диска, а если его там нет — читает звук и ставит куски в очередь.
    fn prepare(&self, place: Place) {
        let (listener, focus, reach, epoch) = {
            let state = self.shared.lock();
            let Some(order) = &state.order else { return };
            let mut needs = order.needs.iter();
            let focus = needs.find(|need| need.source == place.0);
            let focus = focus.map_or(MediaTime::ZERO, |need| need.focus);
            (order.listener.clone(), focus, order.reach, state.epoch)
        };
        let found = TextFolder::of(&place.0, &listener).and_then(|folder| {
            if let Some(spoken) = folder.read(place.1) {
                return Ok(Prepared::Known(spoken));
            }
            if reach == Reach::Stored {
                return Ok(Prepared::Missing);
            }
            let mut pieces = place.1.read(&place.0)?;
            if pieces.is_empty() {
                folder.write(place.1, &[])?;
                return Ok(Prepared::Known(Vec::new()));
            }
            pieces.sort_by_key(|piece| distance(piece, focus));
            Ok(Prepared::Sound(pieces))
        });
        let mut state = self.shared.lock();
        if state.epoch != epoch {
            return;
        }
        match found {
            Ok(Prepared::Known(spoken)) => {
                state.transcripts.put(&place.0, place.1, spoken);
                state.ready.insert(place);
            }
            Ok(Prepared::Missing) => {
                state.missing.insert(place);
            }
            Ok(Prepared::Sound(pieces)) => {
                let open = Open {
                    pieces: pieces.len(),
                    taken: 0,
                    heard: 0,
                    spoken: Vec::new(),
                };
                state.open.insert(place.clone(), open);
                state.queue.extend(pieces.into_iter().map(|piece| Queued {
                    place: place.clone(),
                    piece,
                }));
                return;
            }
            Err(error) => {
                eprintln!("Речь {} не прочитана: {error}", place.0.display());
                state.failed.insert(place.0, error);
            }
        }
        drop(state);
        (self.shared.on_change)();
    }

    fn listen(&mut self) {
        let state = self.shared.lock();
        let Some(order) = &state.order else { return };
        let ear = Ear {
            shared: self.shared.clone(),
            epoch: state.epoch,
        };
        let job = Transcribe::new(order.listener.files.clone(), ear);
        self.ticket = Some((self.neural.run(Urgency::Background, job), state.epoch));
    }

    /// Смотрит, не закончила ли сеть.
    fn look(&mut self) {
        let Some(outcome) = self.ticket.as_ref().and_then(|(ticket, _)| ticket.poll()) else {
            return;
        };
        self.ticket = None;
        if let Err(error) = outcome {
            let mut state = self.shared.lock();
            // Куски, которые сеть унесла с собой, уже не вернутся.
            state.open.clear();
            state.queue.clear();
            eprintln!("Распознавание речи остановлено: {error}");
            state.broken = Some(error.into());
            drop(state);
            (self.shared.on_change)();
        }
    }

    fn save(&self, place: &Place) {
        let (listener, spoken) = {
            let state = self.shared.lock();
            let Some(order) = &state.order else { return };
            let sections = state.transcripts.0.get(&place.0);
            let spoken = sections.and_then(|sections| sections.get(&place.1));
            (order.listener.clone(), spoken.cloned().unwrap_or_default())
        };
        let saved =
            TextFolder::of(&place.0, &listener).and_then(|folder| folder.write(place.1, &spoken));
        if let Err(error) = saved {
            // Текст виден и без этого, просто в следующий раз его придётся услышать снова.
            eprintln!("Текст {} не сохранён: {error}", place.0.display());
        }
    }
}

enum Prepared {
    Known(Vec<Spoken>),
    /// На диске участка нет, а слушать не просили.
    Missing,
    Sound(Vec<Piece>),
}

fn distance(piece: &Piece, focus: MediaTime) -> MediaTime {
    let length = MediaTime::from_samples(piece.sound.len() as i64, neural::speech::RATE);
    let before = piece.start.saturating_sub(focus);
    let after = focus.saturating_sub(piece.start.saturating_add(length));
    before.max(after).max(MediaTime::ZERO)
}

/// Связывает сеть с очередью кусков.
struct Ear {
    shared: Arc<Shared>,
    epoch: u64,
}

impl Dictation for Ear {
    /// Участок и начало куска в файле.
    type Mark = (Place, MediaTime);

    fn next(&mut self) -> Option<neural::speech::Piece<Self::Mark>> {
        let mut state = self.shared.lock();
        if state.epoch != self.epoch {
            return None;
        }
        let Queued { place, piece } = state.queue.pop_front()?;
        if let Some(open) = state.open.get_mut(&place) {
            open.taken += 1;
        }
        // Работник читает следующий участок, пока сеть занята этим.
        self.shared.changed.notify_all();
        Some(neural::speech::Piece {
            mark: (place, piece.start),
            sound: piece.sound,
            language: None,
        })
    }

    fn heard(&mut self, (place, start): Self::Mark, heard: Heard) {
        let mut state = self.shared.lock();
        if state.epoch != self.epoch {
            return;
        }
        let Some(open) = state.open.get_mut(&place) else {
            return;
        };
        let at = |seconds: f32| start.saturating_add(MediaTime::from_secs_f64(seconds.into()));
        open.spoken
            .extend(heard.phrases.into_iter().map(|phrase| Spoken {
                start: at(phrase.seconds.start),
                end: at(phrase.seconds.end),
                text: phrase.text,
                language: heard.language.clone(),
                is_doubtful: heard.is_doubtful,
            }));
        // Куски приходят в том порядке, в каком дописаны.
        open.spoken.sort_by_key(|spoken| spoken.start);
        open.heard += 1;
        let (spoken, is_finished) = (open.spoken.clone(), open.heard == open.pieces);
        state.transcripts.put(&place.0, place.1, spoken);
        if is_finished {
            state.open.remove(&place);
            state.ready.insert(place.clone());
            state.finished.push(place);
        }
        self.shared.changed.notify_all();
        drop(state);
        (self.shared.on_change)();
    }

    fn progress(&self) -> f32 {
        match self.shared.lock().progress() {
            Some(SpeechProgress::Working(share)) => share,
            _ => 1.0,
        }
    }
}
