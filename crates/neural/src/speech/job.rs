//! Задание «записать речь текстом». Декодер ведёт несколько кусков звука сразу; какой дописан,
//! на его место тут же встаёт следующий. Готовый текст проходит через вторую сеть: она находит
//! в звуке каждое слово.
use super::{
    Heard, MARK_SAMPLES, WINDOW_SAMPLES,
    line::Line,
    model::{LANES, SpeechModel},
    run::{Reader, Written},
};
use crate::{
    engine::{Desk, Job, Step},
    error::Result,
    timing::{Timekeeper, TimingModel},
};
use gpu::{Download, Submission};
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    time::Duration,
};

/// Дольше исправная видеокарта один шаг не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Папки с моделями.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechFolders {
    /// Пишет текст: файлы [`super::FILES`].
    pub text: PathBuf,
    /// Находит слова: файлы [`crate::timing::FILES`]. `None`: известно будет только место фраз.
    pub words: Option<PathBuf>,
}

/// Что сделать с куском звука.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Записать текстом. Короткое имя языка; `None` — определить на слух.
    Text { language: Option<String> },
    /// Текст уже есть, нужны места слов.
    Words(Heard),
}

/// Кусок звука для распознавания.
pub struct Piece<M> {
    /// По ней заказчик узнаёт свой кусок в ответе.
    pub mark: M,
    /// Один канал, [`super::RATE`] отсчётов в секунду, не длиннее [`WINDOW_SAMPLES`]: лишнее
    /// модель не услышит.
    pub sound: Vec<f32>,
    pub ask: Ask,
}

/// Кто приносит звук и забирает текст. Порядок кусков выбирает он: сначала то, что человек
/// видит на экране. Зовётся на потоке нейросетей, поэтому долго работать не должен.
pub trait Dictation: Send + 'static {
    type Mark: Send + 'static;

    /// Следующий кусок. Зовётся каждый раз, когда освобождается место. `None` — сейчас ничего
    /// нет; задание закончится, если к этому времени допишет всё начатое.
    fn next(&mut self) -> Option<Piece<Self::Mark>>;

    /// Текст куска готов.
    fn heard(&mut self, mark: Self::Mark, heard: Heard);

    /// Какая доля работы сделана, от нуля до единицы.
    fn progress(&self) -> f32;
}

/// Записать речь текстом.
pub struct Transcribe<D: Dictation> {
    dictation: D,
    folders: SpeechFolders,
    running: Running<D::Mark>,
}

struct Running<M> {
    /// Модели загружаются, когда понадобятся: для мест слов первая не нужна.
    reader: Option<Reader>,
    keeper: Option<Timekeeper>,
    lanes: [Option<Lane<M>>; LANES as usize],
    listening: Option<Listening<M>>,
    /// Оценки, которые видеокарта ещё считает.
    pending: Option<(Download, Submission)>,
    /// Сколько кусков было на каждом языке.
    languages: HashMap<u32, u32>,
    /// Тексты, слова которых ещё не найдены. Первый сейчас ищется, если вторая сеть занята.
    written: VecDeque<Text<M>>,
}

/// Кусок звука с готовым текстом.
struct Text<M> {
    mark: M,
    sound: Vec<f32>,
    heard: Heard,
}

struct Lane<M> {
    mark: M,
    /// Без тишины, которой дополняется короткий кусок.
    sound: Vec<f32>,
    line: Line,
}

/// Кусок, который кодировщик сейчас слушает.
struct Listening<M> {
    lane: usize,
    portion: usize,
    sound: Vec<f32>,
    writer: Lane<M>,
}

impl<D: Dictation> Transcribe<D> {
    pub fn new(folders: SpeechFolders, dictation: D) -> Self {
        Self {
            dictation,
            folders,
            running: Running::new(),
        }
    }
}

impl<M> Running<M> {
    fn new() -> Self {
        Self {
            reader: None,
            keeper: None,
            lanes: std::array::from_fn(|_| None),
            listening: None,
            pending: None,
            languages: HashMap::new(),
            written: VecDeque::new(),
        }
    }

    /// Раздаёт дорожкам готовые оценки; дописанные тексты уходят искать слова.
    fn collect(&mut self, desk: &Desk) -> Result<()> {
        let (Some((download, submission)), Some(reader)) = (self.pending.take(), &self.reader)
        else {
            return Ok(());
        };
        let bytes = download.read(desk.gpu(), submission, PATIENCE)?;
        let mut scores = floats(bytes);
        let vocabulary = &reader.model().vocabulary;
        let width = scores.len() / self.lanes.len();
        for (place, scores) in self.lanes.iter_mut().zip(scores.chunks_exact_mut(width)) {
            let Some(lane) = place else { continue };
            let usual = self
                .languages
                .iter()
                .max_by_key(|(id, count)| (**count, **id));
            let usual = usual.map(|(id, _)| *id);
            let Some(heard) = lane.line.accept(scores, vocabulary, usual) else {
                continue;
            };
            // Пустой кусок о языке соседей ничего не говорит.
            if let Some(language) = lane.line.language().filter(|_| !heard.phrases.is_empty()) {
                *self.languages.entry(language).or_default() += 1;
            }
            if let Some(Lane { mark, sound, .. }) = place.take() {
                self.written.push_back(Text { mark, sound, heard });
            }
        }
        Ok(())
    }

    /// Ищет слова в готовых текстах и отдаёт те, где искать больше нечего. Ответ — работа,
    /// которую надо подождать.
    fn find_words(
        &mut self,
        desk: &Desk,
        folder: Option<&PathBuf>,
        dictation: &mut impl Dictation<Mark = M>,
    ) -> Result<Option<Submission>> {
        while let Some(text) = self.written.front_mut() {
            let Some(folder) = folder.filter(|_| !text.heard.phrases.is_empty()) else {
                self.give_first(dictation);
                continue;
            };
            let keeper = match &mut self.keeper {
                Some(keeper) => keeper,
                None => {
                    let model = desk.model::<TimingModel>(folder)?;
                    self.keeper.insert(Timekeeper::new(desk.gpu(), model)?)
                }
            };
            if !keeper.is_busy() {
                let texts = text.heard.phrases.iter().map(|phrase| phrase.text.as_str());
                keeper.start(&text.sound, texts);
            }
            if let Some(submission) = keeper.step(desk.gpu())? {
                return Ok(Some(submission));
            }
            if let Some(found) = keeper.finish(desk.gpu())? {
                for (phrase, words) in text.heard.phrases.iter_mut().zip(found.phrases) {
                    phrase.set_words(words);
                }
                text.heard.hums = found.hums;
            }
            self.give_first(dictation);
        }
        Ok(None)
    }

    fn give_first(&mut self, dictation: &mut impl Dictation<Mark = M>) {
        if let Some(text) = self.written.pop_front() {
            dictation.heard(text.mark, text.heard);
        }
    }

    /// Берёт следующий кусок, если есть свободная дорожка.
    fn take(
        &mut self,
        desk: &Desk,
        folder: &PathBuf,
        dictation: &mut impl Dictation<Mark = M>,
    ) -> Result<()> {
        if self.listening.is_some() {
            return Ok(());
        }
        let Some(lane) = self.lanes.iter().position(Option::is_none) else {
            return Ok(());
        };
        let Some(Piece {
            mark,
            mut sound,
            ask,
        }) = dictation.next()
        else {
            return Ok(());
        };
        sound.truncate(WINDOW_SAMPLES as usize);
        for sample in &mut sound {
            // Одно «не число» испортило бы весь кусок.
            *sample = if sample.is_finite() { *sample } else { 0.0 };
        }
        let language = match ask {
            Ask::Text { language } => language,
            Ask::Words(heard) => {
                self.written.push_back(Text { mark, sound, heard });
                return Ok(());
            }
        };
        let reader = match &mut self.reader {
            Some(reader) => reader,
            None => {
                let model = desk.model::<SpeechModel>(folder)?;
                self.reader.insert(Reader::new(desk.gpu(), model)?)
            }
        };
        let vocabulary = &reader.model().vocabulary;
        let language = language.and_then(|name| vocabulary.language_id(&name));
        let marks = (sound.len() as u32).div_ceil(MARK_SAMPLES);
        let mut padded = sound.clone();
        padded.resize(WINDOW_SAMPLES as usize, 0.0);
        self.listening = Some(Listening {
            lane,
            portion: 0,
            sound: padded,
            writer: Lane {
                mark,
                sound,
                line: Line::new(language, vocabulary.first_mark + marks),
            },
        });
        Ok(())
    }

    /// Отправляет следующую работу распознавания. `None`: писать нечего.
    fn write_text(&mut self, desk: &Desk) -> Result<Option<Submission>> {
        let Some(reader) = &mut self.reader else {
            return Ok(None);
        };
        if let Some(mut listening) = self.listening.take() {
            let mut computation = desk.gpu().computation()?;
            let (portion, lane) = (listening.portion, listening.lane);
            reader.listen(&mut computation, portion, &listening.sound, lane as u32)?;
            let submission = computation.submit()?;
            listening.portion += 1;
            if listening.portion == reader.portions() {
                self.lanes[lane] = Some(listening.writer);
            } else {
                self.listening = Some(listening);
            }
            return Ok(Some(submission));
        }
        if self.lanes.iter().all(Option::is_none) {
            return Ok(None);
        }
        let vocabulary = &reader.model().vocabulary;
        // Пустая дорожка считается вхолостую: её память всё равно перепишет новый кусок.
        let written = std::array::from_fn(|lane| {
            let lane = self.lanes[lane].as_ref();
            lane.map_or_else(Written::default, |lane| lane.line.next(vocabulary))
        });
        let mut computation = desk.gpu().computation()?;
        let download = reader.write(&mut computation, written)?;
        let submission = computation.submit()?;
        self.pending = Some((download, submission));
        Ok(Some(submission))
    }
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let numbers = bytes.as_chunks::<4>().0.iter();
    numbers.map(|number| f32::from_le_bytes(*number)).collect()
}

impl<D: Dictation> Job for Transcribe<D> {
    type Output = ();

    fn step(&mut self, desk: &Desk) -> Result<Step<()>> {
        let Self {
            dictation,
            folders,
            running,
        } = self;
        running.collect(desk)?;
        let submission = loop {
            // Дослушанный кусок важнее нового: его уже ждут на экране.
            if let Some(submission) = running.find_words(desk, folders.words.as_ref(), dictation)? {
                break submission;
            }
            running.take(desk, &folders.text, dictation)?;
            if let Some(submission) = running.write_text(desk)? {
                break submission;
            }
            if running.written.is_empty() {
                return Ok(Step::Done(()));
            }
        };
        Ok(Step::Working {
            submission,
            progress: dictation.progress().clamp(0.0, 1.0),
        })
    }
}
