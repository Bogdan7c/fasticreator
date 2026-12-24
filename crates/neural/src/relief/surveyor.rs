//! Рельеф одного кадра как задание общей очереди.
use super::{
    model::{Design, ReliefModel, Tiles},
    mould::ANSWER,
};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    picture::Grid,
    retina::{Light, Retina},
    session::{Input, Session},
};
use gpu::{Buffer, Download, Gpu, Slice, Submission, Texture};
use std::{path::PathBuf, sync::Arc, time::Duration};

/// Дольше исправная видеокарта последнюю порцию не считает.
const PATIENCE: Duration = Duration::from_secs(20);

/// Что сеть знает об одной точке.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    /// Куда смотрит поверхность: вправо, вниз и от камеры. Длина — единица.
    pub normal: [f32; 3],
    /// Где точка, в неизвестном масштабе: вправо, вниз и вглубь. Глубина известна с точностью
    /// до общей прибавки, её находят вместе с углом объектива.
    pub place: [f32; 3],
    /// Есть ли здесь поверхность: у неба и бликов её нет.
    pub is_solid: bool,
}

/// Рельеф кадра. Точка с номерами `(x, y)` стоит на [`Relief::share`] сторон кадра.
#[derive(Clone, Debug, PartialEq)]
pub struct Relief {
    width: u32,
    height: u32,
    /// Где точка стоит внутри своей клетки, в её долях.
    seat: f64,
    spots: Vec<Spot>,
}

impl Relief {
    /// Точки стоят посередине клеток. `None` — точек не столько.
    pub fn new(width: u32, height: u32, spots: Vec<Spot>) -> Option<Self> {
        let is_whole = u64::from(width) * u64::from(height) == spots.len() as u64;
        (is_whole && !spots.is_empty()).then_some(Self {
            width,
            height,
            seat: 0.5,
            spots,
        })
    }

    fn read(design: Design, grid: Grid, numbers: &[f32]) -> Option<Self> {
        let spots = numbers.as_chunks::<{ ANSWER as usize }>().0.iter();
        let spots = spots.map(|[nx, ny, nz, share, x, y, z, _]| Spot {
            normal: [*nx, *ny, *nz],
            place: [*x, *y, *z],
            // Испорченное число — тоже не поверхность.
            is_solid: *share > 0.5 && [nx, ny, nz, x, y, z].iter().all(|n| n.is_finite()),
        });
        let relief = Self::new(grid.width, grid.height, spots.collect())?;
        Some(Self {
            seat: design.seat(),
            ..relief
        })
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Точки строка за строкой.
    pub fn spots(&self) -> &[Spot] {
        &self.spots
    }

    /// Где точка в кадре, в долях его сторон.
    pub fn share(&self, column: u32, row: u32) -> [f64; 2] {
        [(column, self.width), (row, self.height)]
            .map(|(place, side)| (f64::from(place) + self.seat) / f64::from(side))
    }
}

/// Смотрит на отдельные кадры: памяти о прошлых у этой сети нет.
pub struct Surveyor {
    gpu: Gpu,
    neural: Neural,
    /// Папка с файлами модели.
    folder: PathBuf,
}

impl Surveyor {
    pub const fn new(gpu: Gpu, neural: Neural, folder: PathBuf) -> Self {
        Self {
            gpu,
            neural,
            folder,
        }
    }

    /// Отправляет кадр и не ждёт. Картинка остаётся в видеопамяти; брошенный талон отменяет счёт.
    pub fn survey(&self, urgency: Urgency, picture: &Texture) -> Result<Ticket<Relief>> {
        let design = Design::of(&self.folder);
        let tiles = Tiles::for_picture(design, picture.size());
        let retina = Retina::new(&self.gpu, "relief", tiles.picture(), Light::IMAGENET)?;
        let shown = retina.show(&self.gpu, "Рельеф: кадр для сети", picture)?;
        let job = Survey {
            key: (self.folder.clone(), design, tiles),
            picture: retina.points().clone(),
            shown,
            stage: Stage::Start,
        };
        Ok(self.neural.run(urgency, job))
    }
}

struct Survey {
    key: (PathBuf, Design, Tiles),
    picture: Arc<Buffer>,
    /// Запись, которая готовит кадр: сеть начинает после неё.
    shown: Submission,
    stage: Stage,
}

enum Stage {
    Start,
    Counting {
        model: Arc<ReliefModel>,
        session: Session,
        portion: usize,
    },
    /// Ответ, который видеокарта ещё дописывает.
    Reading {
        grid: Grid,
        answer: Download,
        submission: Submission,
    },
}

impl Job for Survey {
    type Output = Relief;

    fn step(&mut self, desk: &Desk) -> Result<Step<Relief>> {
        let (model, mut session, portion) = match std::mem::replace(&mut self.stage, Stage::Start) {
            Stage::Start => {
                let model = desk.model::<ReliefModel>(&self.key)?;
                let session = Session::new(desk.gpu(), model.network.clone())?;
                (model, session, 0)
            }
            Stage::Counting {
                model,
                session,
                portion,
            } => (model, session, portion),
            Stage::Reading {
                grid,
                answer,
                submission,
            } => {
                let bytes = answer.read(desk.gpu(), submission, PATIENCE)?;
                let relief = Relief::read(self.key.1, grid, bytemuck::cast_slice(bytes));
                return relief.map(Step::Done).ok_or_else(|| NeuralError::Network {
                    network: "relief".into(),
                    reason: "ответ не того размера".into(),
                });
            }
        };
        let mut computation = desk.gpu().computation()?;
        let whole = Slice {
            buffer: &self.picture,
            offset: 0,
        };
        let input = [(model.picture, Input::Buffer(whole))];
        let inputs: &[_] = if portion == 0 {
            computation.after(self.shown);
            &input
        } else {
            &[]
        };
        session.run_portion(&mut computation, portion, inputs)?;
        let done = portion + 1;
        let portions = model.network.portions();
        let submission;
        self.stage = if done == portions {
            let bytes = session.row_bytes(model.answer);
            let answer = computation.download(session.rows(model.answer), bytes)?;
            submission = computation.submit()?;
            Stage::Reading {
                grid: model.grid,
                answer,
                submission,
            }
        } else {
            submission = computation.submit()?;
            Stage::Counting {
                model,
                session,
                portion: done,
            }
        };
        Ok(Step::Working {
            submission,
            progress: done as f32 / portions as f32,
        })
    }
}
