//! Мягкая маска всего кадра. Трекер знает форму предмета грубо, клетками; здесь вдоль его края
//! расставляются куски, и сеть разбирается в каждом. Кадр и маска остаются в видеопамяти.
use super::{
    MatteModel,
    pieces::{Cells, MARGIN, pieces},
};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency, Waited},
    error::{NeuralError, Result},
    picture::Grid,
    retina::{Light, Retina},
    session::{Input, Session},
};
use gpu::{
    Buffer, Computation, ComputePipeline, ComputeSpec, Dispatch, Download, Gpu, Purpose, Size,
    Slice, Submission, Texture,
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

/// Каков предмет внутри своего края.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inside {
    /// Сплошной: человек, машина, кружка.
    Solid,
    /// Со сквозными местами: волосы веером, ветки. Где трекер внутри сомневается, разбирается сеть.
    Gaps,
}

/// Полоса не бывает шире этой доли кадра. Это не вкус, а безопасность: край ищут перебором соседей, работа растёт как
/// квадрат ширины, и с полосой шире кадра видеокарта не укладывается в срок, после которого ядро её перезапускает.
pub const WIDEST_REACH: f32 = 0.25;

/// Где вдоль края разбирается сеть.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    /// Половина ширины полосы в долях короткой стороны кадра. Волосам нужна широкая, гладкому краю хватает узкой.
    /// Больше [`WIDEST_REACH`] не бывает.
    pub reach: f32,
    pub inside: Inside,
}

impl Band {
    /// Ширина, с которой можно считать. Не число — полосы нет.
    const fn limited(self) -> f32 {
        if self.reach.is_nan() {
            return 0.0;
        }
        self.reach.clamp(0.0, WIDEST_REACH)
    }
}

/// Что человек велел о клетке грубой формы.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Order {
    /// Ничего: решают трекер и сеть.
    #[default]
    None = 0,
    /// Разобрать внимательно, даже если издалека всё ясно.
    Look = 1,
    Object = 2,
    Ground = 3,
}

/// Готовая маска: байт на точку, строка за строкой. 255 — предмет, 0 — фон.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matte {
    pub size: Size,
    pub points: Vec<u8>,
}

/// Рисует край кадр за кадром. Следующий кадр показывают после ответа на прошлый: место у них одно.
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
        let own = Self::open_while_wanted((gpu, neural), folder, (size, side), &|| true)?;
        own.ok_or(NeuralError::Stopped)
    }

    /// То же, но ждут модель, только пока она нужна. `None` — стала не нужна.
    pub fn open_while_wanted(
        (gpu, neural): (Gpu, Neural),
        folder: PathBuf,
        (size, side): (Size, u32),
        is_wanted: &dyn Fn() -> bool,
    ) -> Result<Option<Self>> {
        let prepare = Prepare { folder, size, side };
        let ready = neural.run(Urgency::Interactive, prepare);
        let table = match ready.wait_while_wanted(LOADING, is_wanted) {
            Waited::Answered(outcome) => outcome?,
            Waited::NotWanted => return Ok(None),
            Waited::Late => return Err(NeuralError::Stopped),
        };
        let grid = Grid {
            width: size.width,
            height: size.height,
        };
        Ok(Some(Self {
            retina: Retina::new(&gpu, "matte", grid, Light::EVEN)?,
            gpu,
            neural,
            table: Arc::new(Mutex::new(table)),
        }))
    }

    /// Отправляет кадр и не ждёт. `rough` — грубая форма квадратом на весь кадр, строка за строкой: 128 и
    /// больше — предмет. `orders` — приказ для каждой её клетки; пустой список — приказов нет. Брошенный талон
    /// отменяет счёт.
    pub fn retouch(
        &self,
        urgency: Urgency,
        picture: &Texture,
        rough: &[u8],
        orders: &[Order],
        band: Band,
    ) -> Result<Ticket<Matte>> {
        let shown = self
            .retina
            .show(&self.gpu, "Край: кадр для сети", picture)?;
        let job = Retouch {
            table: self.table.clone(),
            points: self.retina.points().clone(),
            shown,
            rough: rough
                .iter()
                .map(|share| f32::from(*share) - 127.5)
                .collect(),
            orders: packed(orders),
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
    distance: ComputePipeline,
    hint: ComputePipeline,
    glance: ComputePipeline,
    narrow: ComputePipeline,
    gather: ComputePipeline,
    spread: ComputePipeline,
    settle: ComputePipeline,
    size: Size,
    side: u32,
    rough: Buffer,
    orders: Buffer,
    /// Далеко ли от каждой клетки до края.
    distances: Buffer,
    /// Подсказка по одной только грубой форме.
    first_cells: Buffer,
    cells: Buffer,
    piece: Buffer,
    sums: Buffer,
    matte: Buffer,
}

impl Table {
    fn new(gpu: &Gpu, model: Arc<MatteModel>, size: Size, side: u32) -> Result<Self> {
        let piece = model.side();
        let build = |label: &str, text: &str| {
            let wgsl = format!(
                "const SIDE = {side}u;\nconst WIDTH = {}u;\nconst HEIGHT = {}u;\n\
                 const PIECE = {piece}u;\nconst ROW = {}u;\nconst MARGIN = {MARGIN}u;\n{text}",
                size.width,
                size.height,
                row_words(size)
            );
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        const CELLS: &str = include_str!("shaders/cells.wgsl");
        let points = u64::from(size.width) * u64::from(size.height);
        let [rough, cells, own, sums, matte] = [
            u64::from(side * side) * 4,
            u64::from(side * side / 16) * 4,
            u64::from(piece * piece) * 16,
            points * 8,
            u64::from(row_words(size)) * u64::from(size.height) * 4,
        ];
        gpu.make_room(rough * 2 + cells * 3 + own + sums + matte)?;
        let storage = |bytes| gpu.create_storage(Purpose::Tensor, bytes);
        Ok(Self {
            session: Session::new(gpu, model.network().clone())?,
            model,
            distance: build("matte/distance", include_str!("shaders/distance.wgsl"))?,
            hint: build("matte/hint", include_str!("shaders/hint.wgsl"))?,
            glance: build(
                "matte/glance",
                &format!("{CELLS}{}", include_str!("shaders/glance.wgsl")),
            )?,
            narrow: build("matte/narrow", include_str!("shaders/narrow.wgsl"))?,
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
            rough: storage(rough)?,
            orders: storage(cells)?,
            distances: storage(rough)?,
            first_cells: storage(cells)?,
            cells: storage(cells)?,
            piece: storage(own)?,
            sums: storage(sums)?,
            matte: storage(matte)?,
        })
    }

    /// Порций у сети на один кусок.
    fn portions(&self) -> usize {
        self.model.network().portions()
    }

    /// Считает порцию куска, который лежит в `piece`.
    fn run_portion(&mut self, computation: &mut Computation, portion: usize) -> Result<()> {
        let input = [(self.model.picture(), Input::Buffer(whole(&self.piece)))];
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        self.session.run_portion(computation, portion, inputs)
    }

    /// Доли предмета в точках куска.
    fn answer(&self) -> &Buffer {
        self.session.rows(self.model.answer()).buffer
    }

    /// Групп на все точки куска.
    fn piece_groups(&self) -> [u32; 3] {
        let side = self.model.side().div_ceil(GROUP);
        [side, side, 1]
    }

    /// Групп на все клетки: за раз шейдер пишет шестнадцать, а в группе их шестьдесят четыре.
    const fn cell_groups(&self) -> [u32; 3] {
        [(self.side * self.side / 16).div_ceil(64), 1, 1]
    }

    /// Точки маски без хвостов: строки в видеопамяти дополнены до целого числа.
    fn points(&self, words: &[u8]) -> Matte {
        let rows = words.chunks_exact(row_words(self.size) as usize * 4);
        Matte {
            size: self.size,
            points: rows
                .flat_map(|row| &row[..self.size.width as usize])
                .copied()
                .collect(),
        }
    }
}

/// Приказы парами разрядов, как их читают шейдеры.
fn packed(orders: &[Order]) -> Vec<u32> {
    let word = |orders: &[Order]| {
        let pairs = orders.iter().zip((0..).step_by(2));
        pairs.fold(0, |word, (order, shift)| word | (*order as u32) << shift)
    };
    orders.chunks(16).map(word).collect()
}

/// Сколько чисел занимает строка маски: в каждом четыре точки.
const fn row_words(size: Size) -> u32 {
    size.width.div_ceil(4)
}

const fn whole(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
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
    rough: Vec<f32>,
    /// Приказы по шестнадцать в числе. Пусто — их нет.
    orders: Vec<u32>,
    band: Band,
    stage: Stage,
}

enum Stage {
    Start,
    /// Порции сети над всем кадром сразу.
    Glancing {
        portion: usize,
    },
    /// Подсказка, по которой расставят куски.
    Planning(Download, Submission),
    Counting(Counting),
    Ready(Download, Submission),
}

/// Какой кусок и какая его порция следующие.
struct Counting {
    corners: Vec<[u32; 2]>,
    piece: usize,
    portion: usize,
}

impl Job for Retouch {
    type Output = Matte;

    fn step(&mut self, desk: &Desk) -> Result<Step<Matte>> {
        // Кадры идут по одному, поэтому замок свободен. Брошенный на полпути кадр ничего не портит: каждый
        // начинает свои буферы заново.
        let table = self.table.clone();
        let mut table = table.lock().unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut self.stage, Stage::Start) {
            Stage::Start => self.start(&table, desk),
            Stage::Glancing { portion } => self.glance(&mut table, desk, portion),
            Stage::Planning(cells, submission) => {
                let words = cells.read(desk.gpu(), submission, PATIENCE)?;
                let cells = Cells {
                    side: table.side,
                    words: bytemuck::cast_slice(words),
                };
                let first = Counting {
                    corners: pieces(&cells, table.size, table.model.side()),
                    piece: 0,
                    portion: 0,
                };
                self.count(&mut table, desk, first)
            }
            Stage::Counting(counting) => self.count(&mut table, desk, counting),
            Stage::Ready(matte, submission) => {
                let words = matte.read(desk.gpu(), submission, PATIENCE)?;
                Ok(Step::Done(table.points(words)))
            }
        }
    }
}

impl Retouch {
    /// Находит на грубой форме край.
    fn start(&mut self, table: &Table, desk: &Desk) -> Result<Step<Matte>> {
        let mut computation = desk.gpu().computation()?;
        computation.after(self.shown);
        let shape: &[u8] = bytemuck::cast_slice(&self.rough);
        if shape.len() as u64 != table.rough.size() {
            return Err(NeuralError::Network {
                network: "matte".into(),
                reason: format!("в грубой форме {} точек", self.rough.len()),
            });
        }
        computation.write(whole(&table.rough), shape)?;
        let orders: &[u8] = bytemuck::cast_slice(&self.orders);
        if orders.is_empty() {
            computation.clear(&table.orders);
        } else if orders.len() as u64 == table.orders.size() {
            computation.write(whole(&table.orders), orders)?;
        } else {
            return Err(NeuralError::Network {
                network: "matte".into(),
                reason: format!("в приказах {} чисел", self.orders.len()),
            });
        }
        let Size { width, height } = table.size;
        // Полоса одинаковой ширины во все стороны, а клетки вытянуты вместе с кадром.
        let reach = self.band.limited() * width.min(height) as f32 * table.side as f32;
        let reach = [reach / width as f32, reach / height as f32];
        computation.dispatch(&Dispatch {
            pipeline: &table.distance,
            textures: &[],
            buffers: &[&table.rough, &table.distances],
            parameters: bytemuck::cast_slice(&reach),
            groups: [(table.side * table.side).div_ceil(64), 1, 1],
        })?;
        let has_gaps = f32::from(u8::from(self.band.inside == Inside::Gaps));
        computation.dispatch(&Dispatch {
            pipeline: &table.hint,
            textures: &[],
            buffers: &[
                &table.rough,
                &table.distances,
                &table.orders,
                &table.first_cells,
            ],
            parameters: bytemuck::cast_slice(&[reach[0], reach[1], has_gaps, 0.0]),
            groups: table.cell_groups(),
        })?;
        computation.clear(&table.sums);
        self.stage = Stage::Glancing { portion: 0 };
        Ok(Step::Working {
            submission: computation.submit()?,
            progress: 0.0,
        })
    }

    /// Взгляд на весь кадр: по нему видно, где край на самом деле. Одно окошко посреди волос предмета не узнает.
    fn glance(&mut self, table: &mut Table, desk: &Desk, portion: usize) -> Result<Step<Matte>> {
        let mut computation = desk.gpu().computation()?;
        if portion == 0 {
            computation.dispatch(&Dispatch {
                pipeline: &table.glance,
                textures: &[],
                buffers: &[&self.points, &table.first_cells, &table.piece],
                parameters: &[],
                groups: table.piece_groups(),
            })?;
        }
        table.run_portion(&mut computation, portion)?;
        if portion + 1 < table.portions() {
            self.stage = Stage::Glancing {
                portion: portion + 1,
            };
            return Ok(Step::Working {
                submission: computation.submit()?,
                progress: 0.0,
            });
        }
        computation.dispatch(&Dispatch {
            pipeline: &table.narrow,
            textures: &[],
            buffers: &[
                table.answer(),
                &table.first_cells,
                &table.rough,
                &table.orders,
                &table.cells,
            ],
            parameters: &[],
            groups: table.cell_groups(),
        })?;
        let cells = computation.download(whole(&table.cells), table.cells.size())?;
        let submission = computation.submit()?;
        self.stage = Stage::Planning(cells, submission);
        Ok(Step::Working {
            submission,
            progress: 0.0,
        })
    }

    /// Одна порция одного куска, а после последнего — сама маска.
    fn count(&mut self, table: &mut Table, desk: &Desk, now: Counting) -> Result<Step<Matte>> {
        let Counting {
            corners,
            piece,
            portion,
        } = now;
        let Some(corner) = corners.get(piece) else {
            return self.settle(table, desk);
        };
        let mut computation = desk.gpu().computation()?;
        let parameters: &[u8] = bytemuck::cast_slice(corner);
        if portion == 0 {
            computation.dispatch(&Dispatch {
                pipeline: &table.gather,
                textures: &[],
                buffers: &[&self.points, &table.cells, &table.piece],
                parameters,
                groups: table.piece_groups(),
            })?;
        }
        table.run_portion(&mut computation, portion)?;
        let is_last = portion + 1 == table.portions();
        if is_last {
            computation.dispatch(&Dispatch {
                pipeline: &table.spread,
                textures: &[],
                buffers: &[table.answer(), &table.sums],
                parameters,
                groups: table.piece_groups(),
            })?;
        }
        let submission = computation.submit()?;
        let whole = corners.len() * table.portions() + 1;
        let progress = (piece * table.portions() + portion + 1) as f32 / whole as f32;
        let (piece, portion) = if is_last {
            (piece + 1, 0)
        } else {
            (piece, portion + 1)
        };
        self.stage = Stage::Counting(Counting {
            corners,
            piece,
            portion,
        });
        Ok(Step::Working {
            submission,
            progress,
        })
    }

    /// Складывает куски в маску кадра.
    fn settle(&mut self, table: &Table, desk: &Desk) -> Result<Step<Matte>> {
        let mut computation = desk.gpu().computation()?;
        computation.dispatch(&Dispatch {
            pipeline: &table.settle,
            textures: &[],
            buffers: &[&table.sums, &table.cells, &table.matte],
            parameters: &[],
            groups: [
                row_words(table.size).div_ceil(GROUP),
                table.size.height.div_ceil(GROUP),
                1,
            ],
        })?;
        let matte = computation.download(whole(&table.matte), table.matte.size())?;
        let submission = computation.submit()?;
        self.stage = Stage::Ready(matte, submission);
        Ok(Step::Working {
            submission,
            progress: 1.0,
        })
    }
}
