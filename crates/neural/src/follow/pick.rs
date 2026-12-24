//! Что лежит под точкой кадра. Кадр сеть разглядывает один раз, а потом каждый вопрос о нём
//! стоит нескольких миллисекунд: на этом держится подсветка под мышью.
use super::{FollowModel, Hint, Reading, Silhouette, Verdict, decide::ANSWERS, question::Question};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    picture::Grid,
    retina::{Light, Retina},
    session::{Input, Session},
};
use gpu::{Download, Gpu, Slice, Submission, Texture};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Дольше исправная видеокарта последнюю порцию не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Один из ответов на вопрос, что здесь показано.
#[derive(Clone, Debug, PartialEq)]
pub struct Cutout {
    pub silhouette: Silhouette,
    /// Насколько сеть уверена в очертаниях, от нуля до единицы.
    pub quality: f32,
    /// По нему трекер поведёт именно этот предмет: [`Hint::read_as`]. `None` — вопрос был ясный, и ответ один.
    pub reading: Option<Reading>,
}

/// Кадр, который сеть уже разглядела.
pub struct StudiedPicture {
    neural: Neural,
    eyes: Arc<Mutex<Eyes>>,
}

/// Признаки кадра и место для ответа.
struct Eyes {
    model: Arc<FollowModel>,
    image: Session,
    decide: Session,
}

impl StudiedPicture {
    /// Отправляет кадр и не ждёт. Картинка остаётся в видеопамяти; брошенный талон отменяет счёт.
    pub fn study(
        gpu: &Gpu,
        neural: &Neural,
        folder: PathBuf,
        urgency: Urgency,
        picture: Texture,
    ) -> Ticket<Self> {
        let job = Study {
            gpu: gpu.clone(),
            neural: neural.clone(),
            folder,
            picture,
            counting: None,
        };
        neural.run(urgency, job)
    }

    /// Спрашивает, что показано. У одной точки три прочтения: вся вещь, её часть, часть части, порядок
    /// задаёт сеть. На рамку и несколько точек ответ один.
    pub fn ask(&self, urgency: Urgency, hint: Hint) -> Ticket<Vec<Cutout>> {
        let job = Ask {
            eyes: self.eyes.clone(),
            hint,
            portion: 0,
            answer: None,
        };
        self.neural.run(urgency, job)
    }
}

/// Разглядеть кадр.
struct Study {
    gpu: Gpu,
    neural: Neural,
    folder: PathBuf,
    picture: Texture,
    counting: Option<Counting>,
}

struct Counting {
    eyes: Eyes,
    retina: Retina,
    /// Запись, которая готовит кадр: сеть начинает после неё.
    shown: Submission,
    portion: usize,
}

impl Study {
    fn start(&self, desk: &Desk) -> Result<Counting> {
        let model = desk.model::<FollowModel>(&self.folder)?;
        let side = Grid::square(model.sizes.picture);
        let retina = Retina::new(&self.gpu, "pick", side, Light::IMAGENET)?;
        let shown = retina.show(&self.gpu, "Поверхности: кадр для сети", &self.picture)?;
        Ok(Counting {
            eyes: Eyes {
                image: Session::new(&self.gpu, model.image.network.clone())?,
                decide: Session::new(&self.gpu, model.decide.network.clone())?,
                model,
            },
            retina,
            shown,
            portion: 0,
        })
    }
}

impl Job for Study {
    type Output = StudiedPicture;

    fn step(&mut self, desk: &Desk) -> Result<Step<StudiedPicture>> {
        let mut counting = match self.counting.take() {
            Some(counting) => counting,
            None => self.start(desk)?,
        };
        let Counting {
            eyes,
            retina,
            shown,
            portion,
        } = &mut counting;
        let portions = eyes.model.image.network.portions();
        if *portion == portions {
            return Ok(Step::Done(StudiedPicture {
                neural: self.neural.clone(),
                eyes: Arc::new(Mutex::new(counting.eyes)),
            }));
        }
        let mut computation = desk.gpu().computation()?;
        let whole = Slice {
            buffer: retina.points(),
            offset: 0,
        };
        let input = [(eyes.model.image.picture, Input::Buffer(whole))];
        let inputs: &[_] = if *portion == 0 {
            computation.after(*shown);
            &input
        } else {
            &[]
        };
        eyes.image.run_portion(&mut computation, *portion, inputs)?;
        *portion += 1;
        let progress = *portion as f32 / portions as f32;
        self.counting = Some(counting);
        Ok(Step::Working {
            submission: computation.submit()?,
            progress,
        })
    }
}

/// Спросить об одной подсказке.
struct Ask {
    eyes: Arc<Mutex<Eyes>>,
    hint: Hint,
    portion: usize,
    answer: Option<Answer>,
}

/// Ответ, который видеокарта ещё дописывает.
struct Answer {
    silhouettes: Download,
    /// Насколько сеть уверена в каждом ответе, а у ясного вопроса — её решение целиком.
    marks: Download,
    side: u32,
    submission: Submission,
}

impl Job for Ask {
    type Output = Vec<Cutout>;

    fn step(&mut self, desk: &Desk) -> Result<Step<Vec<Cutout>>> {
        if let Some(answer) = self.answer.take() {
            return answer.read(desk.gpu(), self.hint).map(Step::Done);
        }
        // Память одного вопроса следующий пишет заново, поэтому брошенный на полпути не мешает.
        let mut eyes = self.eyes.lock().unwrap_or_else(PoisonError::into_inner);
        let Eyes {
            model,
            image,
            decide,
        } = &mut *eyes;
        let mut computation = desk.gpu().computation()?;
        let question = Question::hinted(self.hint, model.sizes.picture);
        question.ask(
            &mut computation,
            self.portion,
            (&model.decide, decide),
            (&model.image, image),
            image.rows(model.image.fresh),
        )?;
        self.portion += 1;
        let portions = question.portions(&model.decide);
        let (silhouettes, marks) = if self.hint.is_vague() {
            (model.decide.silhouettes, model.decide.qualities)
        } else {
            (model.decide.silhouette, model.decide.verdict)
        };
        let downloads = if self.portion == portions {
            let mut download = |tensor| -> Result<Download> {
                let bytes = decide.row_bytes(tensor);
                Ok(computation.download(decide.rows(tensor), bytes)?)
            };
            Some((download(silhouettes)?, download(marks)?))
        } else {
            None
        };
        let submission = computation.submit()?;
        self.answer = downloads.map(|(silhouettes, marks)| Answer {
            silhouettes,
            marks,
            side: model.sizes.fine().width,
            submission,
        });
        Ok(Step::Working {
            submission,
            progress: self.portion as f32 / portions as f32,
        })
    }
}

impl Answer {
    fn read(&self, gpu: &Gpu, hint: Hint) -> Result<Vec<Cutout>> {
        let silhouettes = self.silhouettes.read(gpu, self.submission, PATIENCE)?;
        let marks = self.marks.read(gpu, self.submission, PATIENCE)?;
        let (silhouettes, marks): (&[f32], &[f32]) = (
            bytemuck::cast_slice(silhouettes),
            bytemuck::cast_slice(marks),
        );
        let cutouts = if hint.is_vague() {
            self.readings(silhouettes, marks)
        } else {
            self.clear(silhouettes, marks).map(|cutout| vec![cutout])
        };
        cutouts.ok_or_else(|| NeuralError::Network {
            network: "follow".into(),
            reason: "ответ не того размера".into(),
        })
    }

    /// Единственный ответ на ясный вопрос. `None` — чисел не столько.
    fn clear(&self, silhouette: &[f32], verdict: &[f32]) -> Option<Cutout> {
        Some(Cutout {
            silhouette: Silhouette::read(self.side, silhouette)?,
            quality: Verdict::read(verdict)?.quality,
            reading: None,
        })
    }

    /// Все прочтения одной точки. `None` — чисел не столько.
    fn readings(&self, silhouettes: &[f32], qualities: &[f32]) -> Option<Vec<Cutout>> {
        silhouettes
            .chunks_exact(silhouettes.len() / ANSWERS as usize)
            .zip(qualities)
            .zip((0..).map(Reading))
            // Первый ответ сеть даёт на ясный вопрос, а одна точка им не бывает.
            .skip(1)
            .map(|((numbers, quality), reading)| {
                Some(Cutout {
                    silhouette: Silhouette::read(self.side, numbers)?,
                    quality: *quality,
                    reading: Some(reading),
                })
            })
            .collect()
    }
}
