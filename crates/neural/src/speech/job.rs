//! Задание «записать речь текстом». Декодер ведёт несколько кусков звука сразу; какой дописан,
//! на его место тут же встаёт следующий.
use super::{
    Heard, MARK_SAMPLES, WINDOW_SAMPLES,
    line::Line,
    model::{LANES, SpeechModel},
    run::{Reader, Written},
};
use crate::{
    engine::{Desk, Job, Step},
    error::Result,
};
use gpu::{Download, Submission};
use std::{collections::HashMap, path::PathBuf, time::Duration};

/// Дольше исправная видеокарта один шаг не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Кусок звука для распознавания.
pub struct Piece<M> {
    /// По ней заказчик узнаёт свой кусок в ответе.
    pub mark: M,
    /// Один канал, [`super::RATE`] отсчётов в секунду, не длиннее [`WINDOW_SAMPLES`]: лишнее
    /// модель не услышит.
    pub sound: Vec<f32>,
    /// Короткое имя языка; `None` — определить на слух.
    pub language: Option<String>,
}

/// Кто приносит звук и забирает текст. Порядок кусков выбирает он: сначала то, что человек
/// видит на экране. Зовётся на потоке нейросетей, поэтому долго работать не должен.
pub trait Dictation: Send + 'static {
    type Mark: Send + 'static;

    /// Следующий кусок. `None` — больше ничего нет, задание допишет начатое и закончится.
    fn next(&mut self) -> Option<Piece<Self::Mark>>;

    /// Текст куска готов.
    fn heard(&mut self, mark: Self::Mark, heard: Heard);

    /// Какая доля работы сделана, от нуля до единицы.
    fn progress(&self) -> f32;
}

/// Записать речь текстом.
pub struct Transcribe<D: Dictation> {
    dictation: D,
    /// Папка с файлами модели.
    folder: PathBuf,
    running: Option<Running<D::Mark>>,
}

struct Running<M> {
    reader: Reader,
    lanes: [Option<Lane<M>>; LANES as usize],
    listening: Option<Listening<M>>,
    /// Оценки, которые видеокарта ещё считает.
    pending: Option<(Download, Submission)>,
    /// Сколько кусков было на каждом языке.
    languages: HashMap<u32, u32>,
    has_more: bool,
}

struct Lane<M> {
    mark: M,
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
    /// `folder` — папка с файлами модели: [`super::FILES`].
    pub const fn new(folder: PathBuf, dictation: D) -> Self {
        Self {
            dictation,
            folder,
            running: None,
        }
    }
}

impl<M> Running<M> {
    fn new(reader: Reader) -> Self {
        Self {
            reader,
            lanes: std::array::from_fn(|_| None),
            listening: None,
            pending: None,
            languages: HashMap::new(),
            has_more: true,
        }
    }

    /// Раздаёт дорожкам готовые оценки и отдаёт дописанные тексты.
    fn collect(&mut self, desk: &Desk, dictation: &mut impl Dictation<Mark = M>) -> Result<()> {
        let Some((download, submission)) = self.pending.take() else {
            return Ok(());
        };
        let bytes = download.read(desk.gpu(), submission, PATIENCE)?;
        let mut scores = floats(bytes);
        let vocabulary = &self.reader.model().vocabulary;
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
            if let Some(lane) = place.take() {
                dictation.heard(lane.mark, heard);
            }
        }
        Ok(())
    }

    /// Берёт следующий кусок, если есть свободная дорожка.
    fn take(&mut self, dictation: &mut impl Dictation<Mark = M>) {
        if self.listening.is_some() || !self.has_more {
            return;
        }
        let Some(lane) = self.lanes.iter().position(Option::is_none) else {
            return;
        };
        let Some(piece) = dictation.next() else {
            self.has_more = false;
            return;
        };
        let vocabulary = &self.reader.model().vocabulary;
        let language = piece.language.as_deref();
        let language = language.and_then(|name| vocabulary.language_id(name));
        let mut sound = piece.sound;
        sound.truncate(WINDOW_SAMPLES as usize);
        let marks = (sound.len() as u32).div_ceil(MARK_SAMPLES);
        for sample in &mut sound {
            // Одно «не число» испортило бы весь кусок.
            *sample = if sample.is_finite() { *sample } else { 0.0 };
        }
        sound.resize(WINDOW_SAMPLES as usize, 0.0);
        self.listening = Some(Listening {
            lane,
            portion: 0,
            sound,
            writer: Lane {
                mark: piece.mark,
                line: Line::new(language, vocabulary.first_mark + marks),
            },
        });
    }

    /// Отправляет порцию прослушивания.
    fn listen(&mut self, desk: &Desk, mut listening: Listening<M>) -> Result<Submission> {
        let mut computation = desk.gpu().computation()?;
        let (portion, lane) = (listening.portion, listening.lane);
        self.reader
            .listen(&mut computation, portion, &listening.sound, lane as u32)?;
        let submission = computation.submit()?;
        listening.portion += 1;
        if listening.portion == self.reader.portions() {
            self.lanes[lane] = Some(listening.writer);
        } else {
            self.listening = Some(listening);
        }
        Ok(submission)
    }

    /// Отправляет один шаг декодера.
    fn write(&mut self, desk: &Desk) -> Result<Submission> {
        let vocabulary = &self.reader.model().vocabulary;
        // Пустая дорожка считается вхолостую: её память всё равно перепишет новый кусок.
        let written = std::array::from_fn(|lane| {
            let lane = self.lanes[lane].as_ref();
            lane.map_or_else(Written::default, |lane| lane.line.next(vocabulary))
        });
        let mut computation = desk.gpu().computation()?;
        let download = self.reader.write(&mut computation, written)?;
        let submission = computation.submit()?;
        self.pending = Some((download, submission));
        Ok(submission)
    }
}

fn floats(bytes: &[u8]) -> Vec<f32> {
    let numbers = bytes.as_chunks::<4>().0.iter();
    numbers.map(|number| f32::from_le_bytes(*number)).collect()
}

impl<D: Dictation> Job for Transcribe<D> {
    type Output = ();

    fn step(&mut self, desk: &Desk) -> Result<Step<()>> {
        let running = match &mut self.running {
            Some(running) => running,
            None => {
                let model = desk.model::<SpeechModel>(&self.folder)?;
                let reader = Reader::new(desk.gpu(), model)?;
                self.running.insert(Running::new(reader))
            }
        };
        running.collect(desk, &mut self.dictation)?;
        running.take(&mut self.dictation);
        let submission = if let Some(listening) = running.listening.take() {
            running.listen(desk, listening)?
        } else if running.lanes.iter().any(Option::is_some) {
            running.write(desk)?
        } else {
            return Ok(Step::Done(()));
        };
        Ok(Step::Working {
            submission,
            progress: self.dictation.progress().clamp(0.0, 1.0),
        })
    }
}
