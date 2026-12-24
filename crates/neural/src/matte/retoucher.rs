//! Мягкая маска всего кадра. Трекер знает форму предмета грубо, клетками; здесь вдоль его края
//! расставляются куски, и сеть разбирается в каждом. Кадр и маска остаются в видеопамяти.
use super::{
    MatteModel,
    pieces::{Cells, MARGIN, pieces},
};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    picture::Grid,
    retina::{Light, Retina},
    session::{Input, Session},
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Download, Gpu, Purpose, Size, Slice,
    Submission, Texture,
};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Дольше исправная видеокарта подсказку не считает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Столько ждём модель с диска вместе с очередью перед ней.
const LOADING: Duration = Duration::from_secs(120);
/// Точек в стороне одной группы шейдеров, которые ходят по кадру.
const GROUP: u32 = 8;

/// Половина ширины полосы вдоль края, где разбирается сеть, в долях короткой стороны кадра. Волосам нужна
/// широкая, гладкому краю хватает узкой.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band(pub f32);

/// Грубая форма предмета на весь кадр: больше нуля — предмет.
#[derive(Clone)]
pub struct Rough {
    pub shape: Arc<Buffer>,
    /// Запись, после которой форма готова. `None` — уже готова.
    pub ready: Option<Submission>,
}

/// Готовая маска: по числу на точку, строка за строкой. Единица — предмет, ноль — фон.
#[derive(Clone)]
pub struct Matte {
    pub shares: Arc<Buffer>,
    pub size: Size,
    /// Запись, после которой маска готова.
    pub ready: Submission,
}

/// Рисует край кадр за кадром. Следующий кадр показывают, когда маска прошлого уже использована: место у
/// них одно.
pub struct Retoucher {
    gpu: Gpu,
    neural: Neural,
    retina: Retina,
    table: Arc<Mutex<Table>>,
}

impl Retoucher {
    /// `size` — в каком размере смотреть на край, `side` — клеток по стороне грубой формы. Загружает модель и
    /// ждёт её. Окну так ждать нельзя: зовут это рабочие потоки.
    pub fn open(gpu: Gpu, neural: Neural, folder: PathBuf, size: Size, side: u32) -> Result<Self> {
        let prepare = Prepare { folder, size, side };
        let ready = neural.run(Urgency::Interactive, prepare);
        let table = ready.wait(LOADING).unwrap_or(Err(NeuralError::Stopped))?;
        let grid = Grid {
            width: size.width,
            height: size.height,
        };
        Ok(Self {
            retina: Retina::new(&gpu, "matte", grid, Light::EVEN)?,
            gpu,
            neural,
            table: Arc::new(Mutex::new(table)),
        })
    }

    /// Отправляет кадр и не ждёт. Брошенный талон отменяет счёт.
    pub fn retouch(
        &self,
        urgency: Urgency,
        picture: &Texture,
        rough: Rough,
        band: Band,
    ) -> Result<Ticket<Matte>> {
        let shown = self
            .retina
            .show(&self.gpu, "Край: кадр для сети", picture)?;
        let job = Retouch {
            table: self.table.clone(),
            points: self.retina.points().clone(),
            shown,
            rough,
            band,
            stage: Stage::Start,
        };
        Ok(self.neural.run(urgency, job))
    }
}

/// Рабочее место: модель, её память и буферы одного кадра.
struct Table {
    model: Arc<MatteModel>,
    session: Session,
    hint: ComputePipeline,
    gather: ComputePipeline,
    spread: ComputePipeline,
    settle: ComputePipeline,
    size: Size,
    side: u32,
    cells: Buffer,
    piece: Buffer,
    sums: Buffer,
    shares: Arc<Buffer>,
}

impl Table {
    fn new(gpu: &Gpu, model: Arc<MatteModel>, size: Size, side: u32) -> Result<Self> {
        let piece = model.side();
        let build = |label: &str, text: &str| {
            let wgsl = format!(
                "const SIDE = {side}u;\nconst WIDTH = {}u;\nconst HEIGHT = {}u;\n\
                 const PIECE = {piece}u;\nconst MARGIN = {MARGIN}u;\n{text}",
                size.width, size.height
            );
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        const CELLS: &str = include_str!("shaders/cells.wgsl");
        let points = u64::from(size.width) * u64::from(size.height);
        let [cells, own, sums, shares] = [
            u64::from(side * side / 16) * 4,
            u64::from(piece * piece) * 16,
            points * 8,
            points * 4,
        ];
        gpu.make_room(cells + own + sums + shares)?;
        let storage = |bytes| gpu.create_storage(Purpose::Tensor, bytes);
        Ok(Self {
            session: Session::new(gpu, model.network().clone())?,
            model,
            hint: build("matte/hint", include_str!("shaders/hint.wgsl"))?,
            gather: build(
                "matte/gather",
                &format!("{CELLS}{}", include_str!("shaders/gather.wgsl")),
            )?,
            spread: build("matte/spread", include_str!("shaders/spread.wgsl"))?,
            settle: build(
                "matte/settle",
                &format!("{CELLS}{}", include_str!("shaders/settle.wgsl")),
            )?,
            size,
            side,
            cells: storage(cells)?,
            piece: storage(own)?,
            sums: storage(sums)?,
            shares: Arc::new(storage(shares)?),
        })
    }

    /// Групп на весь кадр.
    const fn groups(&self) -> [u32; 3] {
        [
            self.size.width.div_ceil(GROUP),
            self.size.height.div_ceil(GROUP),
            1,
        ]
    }
}

struct Prepare {
    folder: PathBuf,
    size: Size,
    side: u32,
}

impl Job for Prepare {
    type Output = Table;

    fn step(&mut self, desk: &Desk) -> Result<Step<Table>> {
        let is_known = self.side.is_multiple_of(4) && self.side > 0;
        if !is_known || self.size.width == 0 || self.size.height == 0 {
            return Err(NeuralError::Network {
                network: "matte".into(),
                reason: format!("кадр {:?}, форма {}", self.size, self.side),
            });
        }
        let model = desk.model::<MatteModel>(&self.folder)?;
        Table::new(desk.gpu(), model, self.size, self.side).map(Step::Done)
    }
}

/// Маска одного кадра.
struct Retouch {
    table: Arc<Mutex<Table>>,
    points: Arc<Buffer>,
    /// Запись, которая готовит кадр.
    shown: Submission,
    rough: Rough,
    band: Band,
    stage: Stage,
}

enum Stage {
    Start,
    /// Подсказка, по которой расставят куски.
    Planning(Download, Submission),
    Counting {
        corners: Vec<[u32; 2]>,
        piece: usize,
        portion: usize,
    },
    Ready(Submission),
}

impl Job for Retouch {
    type Output = Matte;

    fn step(&mut self, desk: &Desk) -> Result<Step<Matte>> {
        // Кадры идут по одному, поэтому замок свободен. Брошенный на полпути кадр ничего не портит: каждый
        // начинает свои буферы заново.
        let table = self.table.clone();
        let mut table = table.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut self.stage, Stage::Start) {
            Stage::Start => self.plan(&table, desk),
            Stage::Planning(cells, submission) => {
                let words = cells.read(desk.gpu(), submission, PATIENCE)?;
                let cells = Cells {
                    side: table.side,
                    words: bytemuck::cast_slice(words),
                };
                let corners = pieces(&cells, table.size, table.model.side());
                self.count(&mut table, desk, corners, 0, 0)
            }
            Stage::Counting {
                corners,
                piece,
                portion,
            } => self.count(&mut table, desk, corners, piece, portion),
            Stage::Ready(ready) => Ok(Step::Done(Matte {
                shares: table.shares.clone(),
                size: table.size,
                ready,
            })),
        }
    }
}

impl Retouch {
    /// Находит на грубой форме край.
    fn plan(&mut self, table: &Table, desk: &Desk) -> Result<Step<Matte>> {
        let mut computation = desk.gpu().computation()?;
        if let Some(ready) = self.rough.ready {
            computation.after(ready);
        }
        computation.after(self.shown);
        let Size { width, height } = table.size;
        // Полоса одинаковой ширины во все стороны, а клетки вытянуты вместе с кадром.
        let reach = self.band.0.max(0.0) * width.min(height) as f32 * table.side as f32;
        let reach = [reach / width as f32, reach / height as f32];
        computation.dispatch(&Dispatch {
            pipeline: &table.hint,
            textures: &[],
            buffers: &[&self.rough.shape, &table.cells],
            parameters: bytemuck::cast_slice(&reach),
            groups: [(table.side * table.side / 16).div_ceil(64), 1, 1],
        })?;
        computation.clear(&table.sums);
        let whole = Slice {
            buffer: &table.cells,
            offset: 0,
        };
        let cells = computation.download(whole, table.cells.size())?;
        let submission = computation.submit()?;
        self.stage = Stage::Planning(cells, submission);
        Ok(Step::Working {
            submission,
            progress: 0.0,
        })
    }

    /// Одна порция одного куска, а после последнего — сама маска.
    fn count(
        &mut self,
        table: &mut Table,
        desk: &Desk,
        corners: Vec<[u32; 2]>,
        piece: usize,
        portion: usize,
    ) -> Result<Step<Matte>> {
        let mut computation = desk.gpu().computation()?;
        let groups = [table.model.side().div_ceil(GROUP); 2];
        let groups = [groups[0], groups[1], 1];
        let portions = table.model.network().portions();
        let done = (piece * portions + portion + 1) as f32;
        let progress = (done / (corners.len() * portions + 1) as f32).min(1.0);
        let Some(corner) = corners.get(piece) else {
            computation.dispatch(&Dispatch {
                pipeline: &table.settle,
                textures: &[],
                buffers: &[&table.sums, &table.cells, &table.shares],
                parameters: &[],
                groups: table.groups(),
            })?;
            let submission = computation.submit()?;
            self.stage = Stage::Ready(submission);
            return Ok(Step::Working {
                submission,
                progress: 1.0,
            });
        };
        let parameters: &[u8] = bytemuck::cast_slice(corner);
        let input = [(
            table.model.picture(),
            Input::Buffer(Slice {
                buffer: &table.piece,
                offset: 0,
            }),
        )];
        if portion == 0 {
            computation.dispatch(&Dispatch {
                pipeline: &table.gather,
                textures: &[],
                buffers: &[&self.points, &table.cells, &table.piece],
                parameters,
                groups,
            })?;
        }
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        table
            .session
            .run_portion(&mut computation, portion, inputs)?;
        let is_last = portion + 1 == portions;
        if is_last {
            computation.dispatch(&Dispatch {
                pipeline: &table.spread,
                textures: &[],
                buffers: &[table.session.rows(table.model.answer()).buffer, &table.sums],
                parameters,
                groups,
            })?;
        }
        let submission = computation.submit()?;
        let (piece, portion) = if is_last {
            (piece + 1, 0)
        } else {
            (piece, portion + 1)
        };
        self.stage = Stage::Counting {
            corners,
            piece,
            portion,
        };
        Ok(Step::Working {
            submission,
            progress,
        })
    }
}
