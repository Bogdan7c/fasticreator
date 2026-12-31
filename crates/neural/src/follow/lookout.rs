//! Слежение как задания общей очереди: один кадр — одно задание.
use super::{FollowModel, Follower, Prompt, Silhouette, Verdict};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency, Waited},
    error::{NeuralError, Result},
    picture::Grid,
    retina::{Light, Retina},
    session::Input,
};
use gpu::{Buffer, Download, Gpu, Slice, Submission, Texture};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Дольше исправная видеокарта последнюю порцию не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Столько ждём модель с диска вместе с очередью перед ней.
const LOADING: Duration = Duration::from_secs(120);

/// Что сеть увидела в кадре.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub verdict: Verdict,
    /// Пустые, если предмета не видно.
    pub silhouette: Silhouette,
}

/// Смотрит за одним предметом. Кадры показывают по порядку, следующий — после ответа на прошлый:
/// у предмета одна память, и у кадра одно место в видеопамяти.
pub struct Lookout {
    gpu: Gpu,
    neural: Neural,
    retina: Retina,
    follower: Arc<Mutex<Follower>>,
}

impl Lookout {
    /// Загружает модель из папки и ждёт её. Окну так ждать нельзя: зовут это рабочие потоки.
    pub fn open(gpu: Gpu, neural: Neural, folder: PathBuf) -> Result<Self> {
        let own = Self::open_while_wanted(gpu, neural, folder, &|| true)?;
        own.ok_or(NeuralError::Stopped)
    }

    /// То же, но ждут её, только пока она нужна. `None` — стала не нужна.
    pub fn open_while_wanted(
        gpu: Gpu,
        neural: Neural,
        folder: PathBuf,
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<Option<Self>> {
        let ready = neural.run(Urgency::Interactive, Prepare { folder });
        let follower = match ready.wait_while_wanted(LOADING, is_wanted) {
            Waited::Answered(outcome) => outcome?,
            Waited::NotWanted => return Ok(None),
            Waited::Late => return Err(NeuralError::Stopped),
        };
        let grid = Grid::square(follower.picture_side());
        Ok(Some(Self {
            retina: Retina::new(&gpu, "follow", grid, Light::IMAGENET)?,
            gpu,
            neural,
            follower: Arc::new(Mutex::new(follower)),
        }))
    }

    /// Показывает сети кадр. Картинка остаётся в видеопамяти.
    pub fn look(
        &self,
        urgency: Urgency,
        picture: &Texture,
        prompt: Prompt,
    ) -> Result<Ticket<Look>> {
        let shown = self
            .retina
            .show(&self.gpu, "Слежение: кадр для сети", picture)?;
        let job = Watch {
            follower: self.follower.clone(),
            picture: self.retina.points().clone(),
            shown,
            prompt,
            portion: 0,
            answer: None,
        };
        Ok(self.neural.run(urgency, job))
    }
}

impl Lookout {
    /// Сколько клеток в стороне [`Self::shape`].
    pub fn shape_side(&self) -> u32 {
        self.lock().shape_side()
    }

    /// Насколько каждая клетка кадра принадлежит предмету, строка за строкой: 128 и больше — предмет. Это форма
    /// с последнего [`Self::look`]; спрашивают её, дождавшись ответа. Ждёт видеокарту.
    pub fn shape(&self) -> Result<Vec<u8>> {
        let follower = self.lock();
        let side = follower.shape_side();
        let mut computation = self.gpu.computation()?;
        let shape = computation.download(follower.shape(), u64::from(side * side) * 4)?;
        let submission = computation.submit()?;
        let numbers: &[f32] = bytemuck::cast_slice(shape.read(&self.gpu, submission, PATIENCE)?);
        // Сеть отвечает числом без границ; в долю его превращает та же кривая, на которой она училась.
        let share = |number: &f32| 1.0 / (1.0 + (-number).exp());
        Ok(numbers
            .iter()
            .map(|number| (share(number) * 255.0).round() as u8)
            .collect())
    }

    fn lock(&self) -> MutexGuard<'_, Follower> {
        // Память, брошенную на полпути, сотрёт следующая рамка.
        self.follower.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Модель с диска и рабочая память для одного предмета.
struct Prepare {
    folder: PathBuf,
}

impl Job for Prepare {
    type Output = Follower;

    fn step(&mut self, desk: &Desk) -> Result<Step<Follower>> {
        let model = desk.model::<FollowModel>(&self.folder)?;
        Follower::new(desk.gpu(), model).map(Step::Done)
    }
}

/// Ответ, который видеокарта ещё дописывает.
struct Answer {
    verdict: Download,
    silhouette: Download,
    side: u32,
    submission: Submission,
}

/// Один кадр.
struct Watch {
    follower: Arc<Mutex<Follower>>,
    picture: Arc<Buffer>,
    /// Запись, которая готовит кадр: сеть начинает после неё.
    shown: Submission,
    prompt: Prompt,
    portion: usize,
    answer: Option<Answer>,
}

impl Job for Watch {
    type Output = Look;

    fn step(&mut self, desk: &Desk) -> Result<Step<Look>> {
        if let Some(answer) = self.answer.take() {
            return answer.read(desk.gpu()).map(Step::Done);
        }
        // Кадры идут по одному, поэтому замок свободен; память, брошенную на полпути, сотрёт
        // следующая рамка.
        let mut follower = self.follower.lock().unwrap_or_else(PoisonError::into_inner);
        let mut computation = desk.gpu().computation()?;
        if self.portion == 0 {
            computation.after(self.shown);
        }
        let picture = Input::Buffer(Slice {
            buffer: &self.picture,
            offset: 0,
        });
        follower.watch(&mut computation, self.portion, picture, &self.prompt)?;
        self.portion += 1;
        let portions = follower.portions(&self.prompt);
        let downloads = if self.portion == portions {
            let (verdict, verdict_bytes) = follower.verdict();
            let (silhouette, silhouette_bytes) = follower.silhouette();
            Some((
                computation.download(verdict, verdict_bytes)?,
                computation.download(silhouette, silhouette_bytes)?,
            ))
        } else {
            None
        };
        let submission = computation.submit()?;
        self.answer = downloads.map(|(verdict, silhouette)| Answer {
            verdict,
            silhouette,
            side: follower.shape_side(),
            submission,
        });
        Ok(Step::Working {
            submission,
            progress: self.portion as f32 / portions as f32,
        })
    }
}

impl Answer {
    fn read(&self, gpu: &Gpu) -> Result<Look> {
        let numbers = |download: &Download| -> Result<Vec<f32>> {
            let bytes = download.read(gpu, self.submission, PATIENCE)?;
            Ok(bytemuck::cast_slice(bytes).to_vec())
        };
        let verdict = Verdict::read(&numbers(&self.verdict)?);
        let silhouette = Silhouette::read(self.side, &numbers(&self.silhouette)?);
        let (verdict, silhouette) = verdict.zip(silhouette).ok_or_else(|| {
            let reason = "ответ не того размера".into();
            let network = "follow".into();
            NeuralError::Network { network, reason }
        })?;
        Ok(Look {
            verdict,
            silhouette,
        })
    }
}
