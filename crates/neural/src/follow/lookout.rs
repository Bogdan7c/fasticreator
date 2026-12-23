//! Слежение как задания общей очереди: один кадр — одно задание.
use super::{FollowModel, Follower, Prompt, Silhouette, Verdict};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    session::Input,
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Download, Gpu, Purpose, Slice, Submission,
    Texture,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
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
    retina: ComputePipeline,
    picture: Arc<Buffer>,
    /// Сторона кадра, которую ждёт сеть.
    side: u32,
    follower: Arc<Mutex<Follower>>,
}

impl Lookout {
    /// Загружает модель из папки и ждёт её. Окну так ждать нельзя: зовут это рабочие потоки.
    pub fn open(gpu: Gpu, neural: Neural, folder: PathBuf) -> Result<Self> {
        let ready = neural.run(Urgency::Interactive, Prepare { folder });
        let follower = ready.wait(LOADING).unwrap_or(Err(NeuralError::Stopped))?;
        let side = follower.picture_side();
        let wgsl = format!(
            "const SIDE = {side}u;\n{}",
            include_str!("shaders/retina.wgsl")
        );
        let retina = gpu.create_compute_pipeline(&ComputeSpec {
            label: "follow/retina",
            wgsl: &wgsl,
            entry: "main",
        })?;
        // Четыре числа на точку.
        let bytes = u64::from(side) * u64::from(side) * 16;
        gpu.make_room(bytes)?;
        Ok(Self {
            picture: Arc::new(gpu.create_storage(Purpose::Tensor, bytes)?),
            gpu,
            neural,
            retina,
            side,
            follower: Arc::new(Mutex::new(follower)),
        })
    }

    /// Показывает сети кадр. Картинка остаётся в видеопамяти.
    pub fn look(
        &self,
        urgency: Urgency,
        picture: &Texture,
        prompt: Prompt,
    ) -> Result<Ticket<Look>> {
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Слежение: кадр для сети");
        let groups = self.side.div_ceil(8);
        recorder.dispatch(&Dispatch {
            pipeline: &self.retina,
            textures: &[picture],
            buffers: &[&self.picture],
            parameters: &[],
            groups: [groups, groups, 1],
        })?;
        recorder.end_span(span);
        let job = Watch {
            follower: self.follower.clone(),
            picture: self.picture.clone(),
            shown: recorder.submit()?,
            prompt,
            portion: 0,
            answer: None,
        };
        Ok(self.neural.run(urgency, job))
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
        follower.watch(&mut computation, self.portion, picture, self.prompt)?;
        self.portion += 1;
        let portions = follower.portions(self.prompt);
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
