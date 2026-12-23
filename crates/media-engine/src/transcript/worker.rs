//! Работник, который слушает нужные участки в фоне.
//!
//! Он читает звук и раскладывает его по очереди, а сеть сама берёт оттуда следующий кусок, как
//! только у неё освобождается место. Поэтому видеокарта не ждёт диска, а смена заказа видна
//! сразу.
use super::{
    Listener, Reach, SpeechNeed, Spoken, SpokenWord, Transcripts,
    section::{Piece, Section},
    shelf::TextFolder,
};
use crate::{
    error::EngineError,
    time::{MediaRange, MediaTime},
};
use neural::{
    Neural, Ticket, Urgency,
    speech::{Ask, Dictation, Heard, Phrase, SpeechFolders, Transcribe},
    timing::Word,
};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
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

    /// Участки, где можно узнать ещё и места слов, готовыми больше не считаются. Их текст
    /// остаётся на виду.
    fn look_for_words(&mut self, listener: &Listener) {
        let transcripts = &self.transcripts;
        self.ready.retain(|(source, section)| {
            let sections = transcripts.0.get(source);
            let spoken = sections.and_then(|sections| sections.get(section));
            !spoken.is_some_and(|spoken| listener.misses_words(spoken))
        });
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
        let is_same_model = previous.is_some_and(|order| {
            let old = &order.listener;
            old.model == listener.model
                && old.files == listener.files
                && old.shelf == listener.shelf
        });
        if !is_same_model {
            state.start_over();
        } else if previous
            .is_some_and(|order| order.reach != reach || order.listener.words != listener.words)
        {
            // Ответ, начатый при прежних правилах, приняли бы за новый.
            state.abandon();
            state.look_for_words(&listener);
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
            // Только после записи: услышанное не должно пропасть вместе с окном.
            if state.is_closed {
                return Task::Close;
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
            let known = folder.read(place.1);
            if reach == Reach::Stored {
                return Ok(known.map_or(Prepared::Missing, Prepared::Known));
            }
            let known = match known {
                Some(spoken) if !listener.misses_words(&spoken) => {
                    return Ok(Prepared::Known(spoken));
                }
                known => known,
            };
            let mut pieces = place.1.read(&place.0)?;
            if let Some(spoken) = &known {
                pieces = with_phrases(pieces, spoken);
            }
            if pieces.is_empty() {
                let spoken = settled(known.unwrap_or_default());
                folder.write(place.1, &spoken)?;
                return Ok(Prepared::Known(spoken));
            }
            pieces.sort_by_key(|piece| distance(piece, focus));
            let spoken = known.unwrap_or_default();
            Ok(Prepared::Sound { pieces, spoken })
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
            Ok(Prepared::Sound { pieces, spoken }) => {
                if !spoken.is_empty() {
                    // Текст уже есть: он виден, пока ищутся слова.
                    let known = spoken.clone();
                    state.transcripts.put(&place.0, place.1, known);
                }
                let open = Open {
                    pieces: pieces.len(),
                    taken: 0,
                    heard: 0,
                    spoken,
                };
                state.open.insert(place.clone(), open);
                state.queue.extend(pieces.into_iter().map(|piece| Queued {
                    place: place.clone(),
                    piece,
                }));
                drop(state);
                (self.shared.on_change)();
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
        let folders = SpeechFolders {
            text: order.listener.files.clone(),
            words: order.listener.words.clone(),
        };
        let job = Transcribe::new(folders, ear);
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
    Sound {
        pieces: Vec<Piece>,
        /// Текст участка, если не хватает только слов.
        spoken: Vec<Spoken>,
    },
}

impl Listener {
    /// Можно ли узнать о фразах больше, чем известно.
    fn misses_words(&self, spoken: &[Spoken]) -> bool {
        self.words.is_some() && spoken.iter().any(|spoken| !spoken.is_studied())
    }
}

/// Раздаёт кускам фразы, слова которых ещё не найдены. Куски без таких фраз слушать незачем.
fn with_phrases(pieces: Vec<Piece>, spoken: &[Spoken]) -> Vec<Piece> {
    let with_phrases = pieces.into_iter().map(|piece| {
        let range = piece.range();
        let phrases: Vec<_> = spoken
            .iter()
            .filter(|spoken| holds(range, spoken))
            .cloned()
            .collect();
        Piece {
            phrases: Some(phrases),
            ..piece
        }
    });
    with_phrases
        .filter(|piece| {
            let mut phrases = piece.phrases.iter().flatten();
            phrases.any(|spoken| !spoken.is_studied())
        })
        .collect()
}

/// Фраза принадлежит куску, в котором лежит её середина.
fn holds(range: MediaRange, spoken: &Spoken) -> bool {
    let middle = spoken.middle();
    middle >= range.start && middle < range.end
}

/// Фразы, слов которых уже негде искать: второй раз за ними не пойдут.
fn settled(mut spoken: Vec<Spoken>) -> Vec<Spoken> {
    for spoken in &mut spoken {
        spoken.words.get_or_insert_default();
        spoken.hums.get_or_insert_default();
    }
    spoken
}

fn distance(piece: &Piece, focus: MediaTime) -> MediaTime {
    let range = piece.range();
    let before = range.start.saturating_sub(focus);
    let after = focus.saturating_sub(range.end);
    before.max(after).max(MediaTime::ZERO)
}

/// Ответ сети → фразы файла. `start` — где кусок начинается.
pub(super) fn from_heard(heard: Heard, start: MediaTime) -> Vec<Spoken> {
    let at = |seconds: f32| start.saturating_add(MediaTime::from_secs_f64(seconds.into()));
    let mut hums = heard.hums.into_iter().peekable();
    let mut phrases = heard.phrases.into_iter().peekable();
    std::iter::from_fn(|| {
        let phrase = phrases.next()?;
        // Запинка достаётся фразе, после слова которой прозвучала.
        let next = phrases.peek().map(|next| next.seconds.start);
        let is_own = |hum: &Range<f32>| next.is_none_or(|next| hum.start < next);
        let hums: Vec<_> = std::iter::from_fn(|| hums.next_if(is_own))
            .map(|hum| MediaRange::new(at(hum.start), at(hum.end)))
            .collect();
        let words = phrase.words.into_iter().map(|word| SpokenWord {
            start: at(word.seconds.start),
            end: at(word.seconds.end),
            text: word.text,
        });
        let words: Vec<_> = words.collect();
        Some(Spoken {
            start: at(phrase.seconds.start),
            end: at(phrase.seconds.end),
            text: phrase.text,
            language: heard.language.clone(),
            is_doubtful: heard.is_doubtful,
            hums: (!words.is_empty()).then_some(hums),
            words: (!words.is_empty()).then_some(words),
        })
    })
    .collect()
}

/// Фразы файла → известный текст для сети.
fn to_heard(phrases: Vec<Spoken>, start: MediaTime) -> Heard {
    let at = |time: MediaTime| time.saturating_sub(start).as_secs_f64() as f32;
    let first = phrases.first();
    Heard {
        language: first.map_or_else(String::new, |spoken| spoken.language.clone()),
        is_doubtful: first.is_some_and(|spoken| spoken.is_doubtful),
        // Их найдут заново вместе со словами.
        hums: Vec::new(),
        phrases: phrases
            .into_iter()
            .map(|spoken| Phrase {
                seconds: at(spoken.start)..at(spoken.end),
                words: spoken
                    .words
                    .into_iter()
                    .flatten()
                    .map(|word| Word {
                        seconds: at(word.start)..at(word.end),
                        text: word.text,
                    })
                    .collect(),
                text: spoken.text,
            })
            .collect(),
    }
}

/// Связывает сеть с очередью кусков.
struct Ear {
    shared: Arc<Shared>,
    epoch: u64,
}

impl Dictation for Ear {
    /// Участок и отрезок файла, который кусок занимает.
    type Mark = (Place, MediaRange);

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
        let mark = (place, piece.range());
        let ask = match piece.phrases {
            Some(phrases) => Ask::Words(to_heard(phrases, piece.start)),
            None => Ask::Text { language: None },
        };
        Some(neural::speech::Piece {
            mark,
            sound: piece.sound,
            ask,
        })
    }

    fn heard(&mut self, (place, range): Self::Mark, heard: Heard) {
        let mut state = self.shared.lock();
        if state.epoch != self.epoch {
            return;
        }
        let order = state.order.as_ref();
        let has_words = order.is_some_and(|order| order.listener.words.is_some());
        let Some(open) = state.open.get_mut(&place) else {
            return;
        };
        // Прежний текст куска, если он был, уступает место такому же, но со словами.
        open.spoken.retain(|spoken| !holds(range, spoken));
        let spoken = from_heard(heard, range.start);
        open.spoken
            .extend(if has_words { settled(spoken) } else { spoken });
        // Куски приходят в том порядке, в каком дописаны.
        open.spoken.sort_by_key(|spoken| spoken.start);
        open.heard += 1;
        let is_finished = open.heard == open.pieces;
        if is_finished && has_words {
            open.spoken = settled(std::mem::take(&mut open.spoken));
        }
        let spoken = open.spoken.clone();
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
