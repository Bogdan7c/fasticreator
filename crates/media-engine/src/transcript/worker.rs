//! Как слушают нужные участки.
//!
//! Своего потока здесь нет: слушает тот, кто позвал [`Hearing::listen`]. Он читает звук и раскладывает его по очереди, а сеть сама берёт оттуда следующий кусок, как
//! только у неё освобождается место. Поэтому видеокарта не ждёт диска, а смена заказа видна сразу.
use super::{
    Listener, Reach, SpeechNeed, Spoken, SpokenWord, Transcripts,
    section::{Piece, Section},
    shelf::TextFolder,
};
use crate::{
    error::EngineError,
    fingerprint::SeenFile,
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
    time::{Duration, Instant},
};

/// Столько кусков лежит наготове: сеть ведёт четыре сразу.
const READY_PIECES: usize = 4;
/// Как часто проверять, не закончила ли сеть.
const CHECK: Duration = Duration::from_millis(30);

/// Сколько верить, что сеть занята делом, когда от неё нет вестей: большая модель грузится с диска не мгновенно, а кусок звука слушает секунд двадцать. Не настройка:
/// это граница между «долго» и «зависло».
const BUSY_FOR: Duration = Duration::from_secs(60);

/// Что слышно о работе прямо сейчас.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sign {
    /// Готовая доля заказа.
    pub share: f32,
    /// Есть ли вести от диска и сети. Нет — кто-то из них завис.
    pub is_alive: bool,
}

/// Чьё сейчас дело. Выдаёт это хозяин ([`Hearing::begin`]), и с каждым следующим прежнее теряет силу: руку могли заменить, пока её держал мёртвый диск, а проект — сменить. Очнувшись,
/// она не вправе ни просить, ни слушать, ни менять то, что о речи известно.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListeningTurn(u64);

/// Расслышанное и то, всё ли это, одного и того же мига. Спрошенные врозь, они расходятся: последнюю реплику дослушивают как раз между двумя вопросами.
#[derive(Clone, Default)]
pub struct HeardSpeech {
    pub transcripts: Transcripts,
    /// `None`: ничего не заказано.
    pub progress: Option<SpeechProgress>,
}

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
    /// Каким увидели каждый файл заказа. Всё, что о файле известно, известно об этом.
    files: HashMap<PathBuf, SeenFile>,
    /// У кого сейчас дело: [`ListeningTurn`].
    turn: u64,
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
    /// Растёт с каждой новостью: прочитан участок, расслышан кусок.
    news: u64,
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

    /// Запоминает, какими файлы увидели сейчас. Под прежним именем лежит другой — всё, что о нём знали, было не о нём.
    fn see(&mut self, files: Vec<SeenFile>) {
        for file in files {
            let known = self.files.get(file.path());
            if known.is_some_and(|known| *known != file) {
                let source = file.path();
                self.transcripts.forget(source);
                self.ready.retain(|(own, _)| own != source);
                self.finished.retain(|(own, _)| own != source);
                // Куски прежней записи уже могут быть у сети, и ответ о них приняли бы за ответ о новой.
                self.abandon();
            }
            self.files.insert(file.path().to_owned(), file);
        }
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

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // Каждая правка под замком завершена: паника соседа их не портит.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Чем слушают.
#[derive(Clone, Copy)]
pub struct ListeningMeans<'a> {
    /// Нейросети. Зовут, только когда до них дошло: готовому тексту с диска они не нужны.
    pub network: &'a dyn Fn() -> Result<Neural, EngineError>,
    /// Занимает полку с текстами, пока туда пишут: её могут и очищать. `false` — ждать её больше не стали, и ничего не записано.
    pub on_shelf: &'a dyn Fn(&mut dyn FnMut()) -> bool,
}

/// Речь, которую слушают: что заказано, что уже слышно и чего ещё нет. Диска и сети здесь нет, их даёт тот, кто слушает. Копия — та же самая память.
#[derive(Clone, Default)]
pub struct Hearing(Arc<Shared>);

impl Hearing {
    /// Дело начинает новый слушатель, а прежний его теряет. Куски, которые тот унёс с собой, уже не вернутся, и берут их заново.
    pub fn begin(&self) -> ListeningTurn {
        let mut state = self.0.lock();
        state.turn += 1;
        state.abandon();
        self.0.changed.notify_all();
        ListeningTurn(state.turn)
    }

    /// У кого дело сейчас.
    #[cfg(test)]
    pub(super) fn turn_now(&self) -> ListeningTurn {
        ListeningTurn(self.0.lock().turn)
    }

    /// Слушает заказанное, пока не станет известно всё, и возвращается. `false` — дело тем временем отдали другому. `watch` слышит о ходе дела много раз в секунду и отвечает, продолжать ли. Велели бросить —
    /// недослушанные куски забываются, а услышанное ложится на диск. Сменить заказ можно и так: бросить, попросить о другом и слушать снова.
    ///
    pub fn listen(
        &self,
        turn: ListeningTurn,
        means: &ListeningMeans<'_>,
        watch: &mut dyn FnMut(Sign) -> bool,
    ) -> bool {
        Worker::new(Arc::clone(&self.0), turn, means).run(watch)
    }

    /// Говорит, что нужно теперь; прежние просьбы забываются. Уже услышанное остаётся, пока не
    /// сменится модель или сам файл. После неудачи заказ, даже прежний, пробует снова.
    ///
    /// `files` — какими файлы заказа увидели перед этим: на диск здесь не ходят, под замком он держал бы и тех, кто только читает. `false` — дело уже у другого, и ничего не
    /// изменилось.
    #[must_use = "отказ значит, что дело больше не у того, кто просит"]
    pub fn want(
        &self,
        turn: ListeningTurn,
        listener: Listener,
        (needs, files): (Vec<SpeechNeed>, Vec<SeenFile>),
        reach: Reach,
    ) -> bool {
        let mut state = self.0.lock();
        if state.turn != turn.0 {
            return false;
        }
        let is_new = |file: &SeenFile| state.files.get(file.path()) != Some(file);
        let has_new_files = files.iter().any(is_new);
        state.see(files);
        let previous = state.order.as_ref();
        let is_known = !has_new_files
            && previous.is_some_and(|order| {
                order.listener == listener && order.needs == needs && order.reach == reach
            });
        if is_known && state.failed.is_empty() && state.broken.is_none() {
            return true;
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
        self.0.changed.notify_all();
        true
    }

    /// Текст больше не нужен: работа останавливается на полуслове, и дела нет ни у кого.
    pub fn stop(&self) {
        let mut state = self.0.lock();
        state.turn += 1;
        if state.order.take().is_some() {
            state.start_over();
            self.0.changed.notify_all();
        }
    }

    pub fn transcripts(&self) -> Transcripts {
        self.0.lock().transcripts.clone()
    }

    /// `None`: ничего не заказано.
    pub fn progress(&self) -> Option<SpeechProgress> {
        self.0.lock().progress()
    }

    /// То и другое разом.
    pub fn heard(&self) -> HeardSpeech {
        let state = self.0.lock();
        HeardSpeech {
            transcripts: state.transcripts.clone(),
            progress: state.progress(),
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

/// Чем заняться дальше.
enum Task {
    Save(Place),
    Prepare(Place),
    Listen,
    Look,
    /// Всё, что можно было узнать, известно.
    Rest,
}

struct Worker<'a> {
    shared: Arc<Shared>,
    means: &'a ListeningMeans<'a>,
    turn: u64,
    /// Идущее задание и модель, для которой его начали.
    ticket: Option<(Ticket<()>, u64)>,
    /// Последняя новость и когда она пришла.
    heard_from: (u64, Instant),
}

impl<'a> Worker<'a> {
    fn new(shared: Arc<Shared>, turn: ListeningTurn, means: &'a ListeningMeans<'a>) -> Self {
        Self {
            shared,
            means,
            turn: turn.0,
            ticket: None,
            heard_from: (0, Instant::now()),
        }
    }

    /// Всё, что меняют, меняют отсюда. `None` — дело уже у другого, и трогать там больше нечего.
    fn own(&self) -> Option<MutexGuard<'_, State>> {
        let state = self.shared.lock();
        (state.turn == self.turn).then_some(state)
    }

    /// `false` — дело тем временем отдали другому.
    fn run(mut self, watch: &mut dyn FnMut(Sign) -> bool) -> bool {
        while self.own().is_some() && watch(self.sign()) {
            match self.next_task() {
                Task::Save(place) => self.save(place),
                Task::Prepare(place) => self.prepare(place, watch),
                Task::Listen => self.listen(),
                Task::Look => self.look(),
                Task::Rest => break,
            }
        }
        self.leave();
        self.own().is_some()
    }

    /// Куски, которые сеть унесла с собой, уже не вернутся, а услышанное не должно пропасть.
    fn leave(&mut self) {
        self.ticket = None;
        let finished = {
            let Some(mut state) = self.own() else { return };
            state.abandon();
            std::mem::take(&mut state.finished)
        };
        finished.into_iter().for_each(|place| self.save(place));
    }

    fn sign(&mut self) -> Sign {
        let state = self.shared.lock();
        let share = match state.progress() {
            Some(SpeechProgress::Working(share)) => share,
            _ => 1.0,
        };
        let news = state.news;
        drop(state);
        if self.heard_from.0 != news {
            self.heard_from = (news, Instant::now());
        }
        Sign {
            share,
            is_alive: self.heard_from.1.elapsed() < BUSY_FOR,
        }
    }

    fn next_task(&mut self) -> Task {
        let shared = self.shared.clone();
        let mut state = shared.lock();
        if state.turn != self.turn {
            // Пока мы висели, дело взял другой.
            return Task::Rest;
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
        if state.order.is_some() && state.broken.is_none() {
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
        Task::Rest
    }

    /// Достаёт участок с диска, а если его там нет — читает звук и ставит куски в очередь.
    fn prepare(&self, place: Place, watch: &mut dyn FnMut(Sign) -> bool) {
        let (listener, focus, reach, epoch, seen) = {
            let state = self.shared.lock();
            let Some(order) = &state.order else { return };
            let mut needs = order.needs.iter();
            let focus = needs.find(|need| need.source == place.0);
            let focus = focus.map_or(MediaTime::ZERO, |need| need.focus);
            let seen = state.files.get(&place.0).cloned();
            (
                order.listener.clone(),
                focus,
                order.reach,
                state.epoch,
                seen,
            )
        };
        // Звук читают порциями, и каждая — весть: участок с медленного диска идёт не одну секунду.
        let mut go_on = || {
            let share = self.shared.lock().progress();
            let share = match share {
                Some(SpeechProgress::Working(share)) => share,
                _ => 0.0,
            };
            watch(Sign {
                share,
                is_alive: true,
            })
        };
        // Когда заказывали, файла могло и не быть на месте.
        let seen = seen.map_or_else(|| SeenFile::of(&place.0), Ok);
        let found = seen.and_then(|file| {
            let own = self.own();
            own.ok_or(EngineError::Cancelled)?.see(vec![file.clone()]);
            let folder = TextFolder::seen(&file, &listener);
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
            let mut pieces = place.1.read(&place.0, &mut go_on)?;
            file.check()?;
            if let Some(spoken) = &known {
                pieces = with_phrases(pieces, spoken);
            }
            if pieces.is_empty() {
                let spoken = settled(known.unwrap_or_default());
                if !self.write(&folder, place.1, &spoken)? {
                    return Err(EngineError::Cancelled);
                }
                return Ok(Prepared::Known(spoken));
            }
            pieces.sort_by_key(|piece| distance(piece, focus));
            let spoken = known.unwrap_or_default();
            Ok(Prepared::Sound { pieces, spoken })
        });
        let Some(mut state) = self.own() else { return };
        state.news += 1;
        if state.epoch != epoch {
            return;
        }
        match found {
            // Бросить велели посреди чтения: файл тут ни при чём.
            Err(EngineError::Cancelled) => {}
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
            }
            Err(error) => {
                eprintln!("Речь {} не прочитана: {error}", place.0.display());
                state.failed.insert(place.0, error);
            }
        }
    }

    fn listen(&mut self) {
        let neural = match (self.means.network)() {
            Ok(neural) => neural,
            Err(error) => {
                if let Some(mut state) = self.own() {
                    state.broken = Some(error);
                }
                return;
            }
        };
        let Some(state) = self.own() else { return };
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
        let ticket = (neural.run(Urgency::Background, job), state.epoch);
        drop(state);
        self.ticket = Some(ticket);
    }

    /// Смотрит, не закончила ли сеть.
    fn look(&mut self) {
        let Some(outcome) = self.ticket.as_ref().and_then(|(ticket, _)| ticket.poll()) else {
            return;
        };
        self.ticket = None;
        if let Err(error) = outcome {
            let Some(mut state) = self.own() else { return };
            // Куски, которые сеть унесла с собой, уже не вернутся.
            state.open.clear();
            state.queue.clear();
            eprintln!("Распознавание речи остановлено: {error}");
            state.broken = Some(error.into());
        }
    }

    /// Кладёт участок на полку, пока её не очищают. `false` — ждать её больше не стали.
    fn write(
        &self,
        folder: &TextFolder,
        section: Section,
        spoken: &[Spoken],
    ) -> Result<bool, EngineError> {
        let mut written = Ok(());
        let is_taken = (self.means.on_shelf)(&mut || written = folder.write(section, spoken));
        written.map(|()| is_taken)
    }

    /// Записывает дослушанное. Полки не дали — оно остаётся в памяти, и запишет его следующий, кто сядет слушать.
    fn save(&self, place: Place) {
        let (folder, spoken) = {
            let state = self.shared.lock();
            let sections = state.transcripts.0.get(&place.0);
            let spoken = sections.and_then(|sections| sections.get(&place.1));
            // Имя дают по файлу, в котором это услышали, а не по тому, что лежит на его месте сейчас.
            let known = (&state.order, state.files.get(&place.0), spoken);
            let (Some(order), Some(file), Some(spoken)) = known else {
                // Забыли и сам текст: беречь нечего.
                return;
            };
            (TextFolder::seen(file, &order.listener), spoken.clone())
        };
        match self.write(&folder, place.1, &spoken) {
            Ok(true) => {}
            // Дело уже у другого — запишет он: участок остался и у него.
            Ok(false) => {
                if let Some(mut state) = self.own() {
                    state.finished.push(place);
                }
            }
            // Текст виден и без этого, просто в следующий раз его придётся услышать снова.
            Err(error) => eprintln!("Текст {} не сохранён: {error}", place.0.display()),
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
        state.news += 1;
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
    }

    fn progress(&self) -> f32 {
        match self.shared.lock().progress() {
            Some(SpeechProgress::Working(share)) => share,
            _ => 1.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ни диск, ни сеть долго не дают о себе знать — о жизни больше не говорят, и работу вправе остановить. Любая новость это отменяет.
    #[test]
    fn a_silent_network_is_not_alive() {
        let hearing = Hearing::default();
        let network = || Err(EngineError::Cancelled);
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        let mut worker = Worker::new(Arc::clone(&hearing.0), hearing.turn_now(), &means);
        assert!(worker.sign().is_alive);
        worker.heard_from.1 = Instant::now().checked_sub(BUSY_FOR).unwrap();
        assert!(!worker.sign().is_alive);
        hearing.0.lock().news += 1;
        assert!(worker.sign().is_alive);
    }

    /// Расслышанный кусок — новость. Без неё долгую запись, которую сеть слушает дольше минуты, сочли бы зависшей и бросили.
    #[test]
    fn a_heard_piece_is_a_sign_of_life() {
        let hearing = Hearing::default();
        let network = || Err(EngineError::Cancelled);
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        let mut worker = Worker::new(Arc::clone(&hearing.0), hearing.turn_now(), &means);
        let place = (PathBuf::from("talk.wav"), Section(0));
        let open = Open {
            pieces: 2,
            taken: 1,
            heard: 0,
            spoken: Vec::new(),
        };
        hearing.0.lock().open.insert(place.clone(), open);
        worker.heard_from.1 = Instant::now().checked_sub(BUSY_FOR).unwrap();
        assert!(!worker.sign().is_alive);
        let mut ear = Ear {
            shared: Arc::clone(&hearing.0),
            epoch: worker.shared.lock().epoch,
        };
        let range = MediaRange::new(MediaTime::ZERO, MediaTime::from_secs_f64(20.0));
        let heard = Heard {
            language: "ru".to_owned(),
            phrases: Vec::new(),
            hums: Vec::new(),
            is_doubtful: false,
        };
        ear.heard((place, range), heard);
        assert!(worker.sign().is_alive);
    }

    /// Дело отдали другому, пока прежний слушатель висел на диске. Очнувшись, он не просит, не слушает и не трогает того, что заказал новый.
    #[test]
    fn a_former_listener_touches_nothing() {
        let hearing = Hearing::default();
        let network = || Err(EngineError::Neural("видеокарты нет".into()));
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        let need = |end| SpeechNeed {
            source: "/nonexistent/talk.wav".into(),
            start: MediaTime::ZERO,
            end: MediaTime::from_secs_f64(end),
            focus: MediaTime::ZERO,
        };
        let listener = Listener {
            model: "tiny".into(),
            files: PathBuf::new(),
            words: None,
            shelf: PathBuf::new(),
        };
        let want = |turn, end| {
            let order = (vec![need(end)], Vec::new());
            hearing.want(turn, listener.clone(), order, Reach::Everything)
        };
        let former = hearing.begin();
        assert!(want(former, 5.0));
        let present = hearing.begin();
        assert!(want(present, 90.0));
        let place = (PathBuf::from("/nonexistent/talk.wav"), Section(0));
        let open = Open {
            pieces: 2,
            taken: 1,
            heard: 1,
            spoken: Vec::new(),
        };
        hearing.0.lock().open.insert(place.clone(), open);
        let seen = |hearing: &Hearing| {
            let state = hearing.0.lock();
            let places = state.order.as_ref().unwrap().places.len();
            (state.epoch, places, state.open.contains_key(&place))
        };
        let before = seen(&hearing);
        assert!(!want(former, 5.0), "прежнему отказывают");
        let mut asked = 0;
        let is_ours = hearing.listen(former, &means, &mut |_| {
            asked += 1;
            true
        });
        assert!(!is_ours && asked == 0);
        assert_eq!(seen(&hearing), before);
        // Проект сменили: дела нет ни у кого.
        hearing.stop();
        assert!(!want(present, 90.0) && hearing.progress().is_none());
    }

    /// Участок дослушали, а файл тем временем заменили. Текст ложится под именем той записи, в которой его услышали, а о новой не говорит ничего.
    #[test]
    fn a_heard_section_is_kept_for_the_file_it_was_heard_in() {
        let folder = std::env::temp_dir().join(format!("transcript-kept-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("talk.wav");
        std::fs::write(&source, "one").unwrap();
        let listener = Listener {
            model: "tiny".into(),
            files: folder.join("model"),
            words: None,
            shelf: folder.join("texts"),
        };
        let hearing = Hearing::default();
        let need = SpeechNeed {
            source: source.clone(),
            start: MediaTime::ZERO,
            end: MediaTime::from_secs_f64(5.0),
            focus: MediaTime::ZERO,
        };
        let files = vec![SeenFile::of(&source).unwrap()];
        let turn = hearing.begin();
        assert!(hearing.want(
            turn,
            listener.clone(),
            (vec![need], files),
            Reach::Everything
        ));
        let former = TextFolder::of(&source, &listener).unwrap();
        let place = (source.clone(), Section(0));
        let open = Open {
            pieces: 1,
            taken: 1,
            heard: 0,
            spoken: Vec::new(),
        };
        let epoch = {
            let mut state = hearing.0.lock();
            state.open.insert(place.clone(), open);
            state.epoch
        };
        let mut ear = Ear {
            shared: Arc::clone(&hearing.0),
            epoch,
        };
        let range = MediaRange::new(MediaTime::ZERO, MediaTime::from_secs_f64(5.0));
        let phrase = Phrase {
            seconds: 1.0..2.0,
            words: Vec::new(),
            text: "раз".into(),
        };
        let heard = Heard {
            language: "ru".into(),
            is_doubtful: false,
            hums: Vec::new(),
            phrases: vec![phrase],
        };
        ear.heard((place, range), heard);
        std::fs::write(&source, "another").unwrap();

        let network = || Err(EngineError::Cancelled);
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|write| {
                write();
                true
            },
        };
        hearing.listen(turn, &means, &mut |_| false);
        let now = TextFolder::of(&source, &listener).unwrap();
        assert_eq!(now.read(Section(0)), None, "чужой текст у новой записи");
        let kept = former.read(Section(0)).unwrap();
        assert_eq!(kept.len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Слушатель завис на полке, и вместо него сел другой. Прежний вернулся — и не трогает ни чужих кусков, ни чужого дела.
    #[test]
    fn a_listener_that_was_given_up_on_leaves_the_next_alone() {
        let hearing = Hearing::default();
        let network = || Err(EngineError::Cancelled);
        let means = ListeningMeans {
            network: &network,
            on_shelf: &|_| false,
        };
        let mut former = Worker::new(Arc::clone(&hearing.0), hearing.begin(), &means);
        let mut next = Worker::new(Arc::clone(&hearing.0), hearing.begin(), &means);
        let place = (PathBuf::from("/talk.wav"), Section(0));
        let epoch = {
            let mut state = hearing.0.lock();
            state.finished.push(place.clone());
            state.epoch
        };
        assert!(matches!(former.next_task(), Task::Rest));
        former.leave();
        {
            let state = hearing.0.lock();
            assert_eq!((state.epoch, state.finished.len()), (epoch, 1));
        }
        assert!(matches!(next.next_task(), Task::Save(_)));
    }
}
