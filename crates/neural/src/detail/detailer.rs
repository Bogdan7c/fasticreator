//! Кадр → тот же кадр, но больше и чётче. Всё остаётся в видеопамяти.
use super::{
    model::{DetailModel, DetailNetwork, Layout},
    tiles::{OVERLAP, Tiles},
};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    session::{Input, Session},
};
use gpu::{
    Buffer, ComputePipeline, ComputeSpec, Dispatch, Format, Gpu, Purpose, Size, Slice, Submission,
    Texture,
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Столько ждём сборку сети вместе с очередью перед ней.
const LOADING: Duration = Duration::from_secs(120);
/// Точек в стороне одной группы шейдеров, которые ходят по кадру.
const GROUP: u32 = 8;

/// Сторона клетки, по которой сверяют общий цвет, в точках исходника. Мельче — сеть лишилась бы и своих деталей.
const CELL: u32 = 24;

/// Как в кадре записаны уровни: `записано = уровень · gain + shift`. Уровень — цвет, закодированный, как в файле, от
/// нуля до единицы.
#[derive(Clone, Copy, Debug)]
pub struct Levels {
    pub gain: f32,
    pub shift: f32,
}

impl Levels {
    /// Уровни записаны как есть.
    pub const PLAIN: Self = Self {
        gain: 1.0,
        shift: 0.0,
    };
}

/// Готовый кадр. Читать его можно после записи `ready`.
#[derive(Clone)]
pub struct Detailed {
    pub picture: Texture,
    pub ready: Submission,
}

/// Что приходит и что должно выйти.
#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub network: DetailNetwork,
    /// Размер исходных кадров.
    pub size: Size,
    /// Размер готовых. Во сколько раз увеличивает сама сеть, знать не нужно: лишнее уменьшится.
    pub target: Size,
    pub levels: Levels,
}

/// Прибавляет детали кадрам одного размера, по одному: место для работы у них общее. Следующий заказывают после ответа
/// на прошлый.
pub struct Detailer {
    neural: Neural,
    table: Arc<Mutex<Table>>,
    size: Size,
}

impl Detailer {
    /// Собирает сеть и ждёт её: окну так ждать нельзя, зовут это рабочие потоки.
    pub fn open(neural: Neural, order: Order) -> Result<Self> {
        let ready = neural.run(Urgency::Interactive, Prepare(order));
        let table = ready.wait(LOADING).unwrap_or(Err(NeuralError::Stopped))?;
        Ok(Self {
            neural,
            table: Arc::new(Mutex::new(table)),
            size: order.size,
        })
    }

    /// Прибавляет кадру деталей. Ответ записан в тех же уровнях, а общий цвет у него остаётся прежним. Не ждёт;
    /// брошенный талон отменяет счёт.
    pub fn enlarge(&self, urgency: Urgency, picture: &Texture) -> Result<Ticket<Detailed>> {
        if picture.size() != self.size {
            return Err(fault(format!(
                "кадр {:?}, а ждали {:?}",
                picture.size(),
                self.size
            )));
        }
        let job = Enlarge {
            table: self.table.clone(),
            picture: picture.clone(),
            tile: 0,
            portion: 0,
        };
        Ok(self.neural.run(urgency, job))
    }
}

fn fault(reason: String) -> NeuralError {
    NeuralError::Network {
        network: "detail".into(),
        reason,
    }
}

/// Рабочее место: сеть, её память и буферы одного кадра.
struct Table {
    model: Arc<DetailModel>,
    session: Session,
    cut: ComputePipeline,
    lay: ComputePipeline,
    tint: ComputePipeline,
    finish: ComputePipeline,
    tiles: Tiles,
    size: Size,
    target: Size,
    cells: [u32; 2],
    /// Плитка на вход сети.
    points: Buffer,
    /// Сумма ответов всех плиток и их веса.
    sums: Buffer,
    /// Насколько сеть увела цвет в каждой клетке.
    shifts: Buffer,
    /// Готовый кадр, строка за строкой.
    ready: Buffer,
    /// Последняя запись, которая трогала эти буферы: следующая начинается после неё.
    last: Option<Submission>,
}

impl Table {
    fn new(gpu: &Gpu, model: Arc<DetailModel>, tiles: Tiles, order: Order) -> Result<Self> {
        let Order {
            size,
            target,
            levels,
            ..
        } = order;
        let cells = [size.width, size.height].map(|side| side.div_ceil(CELL));
        let build = |label: &str, text: &str| {
            let wgsl = format!(
                "const TILE = vec2u({}u, {}u);\nconst FRAME = vec2u({}u, {}u);\n\
                 const TARGET = vec2u({}u, {}u);\nconst CELLS = vec2u({}u, {}u);\nconst CELL = {CELL}u;\nconst OVERLAP = {}.0;\n\
                 const SCALE = {}u;\nconst CHANNELS = {}u;\nconst IS_PACKED = {};\n\
                 const GAIN = {:?};\nconst SHIFT = {:?};\n{text}",
                tiles.grid.width,
                tiles.grid.height,
                size.width,
                size.height,
                target.width,
                target.height,
                cells[0],
                cells[1],
                OVERLAP,
                model.scale,
                model.network.shape(model.answer).channels,
                model.layout == Layout::Packed,
                levels.gain,
                levels.shift
            );
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        let cut = build("detail/cut", include_str!("shaders/cut.wgsl"))?;
        let lay = build("detail/lay", include_str!("shaders/lay.wgsl"))?;
        let tint = build("detail/tint", include_str!("shaders/tint.wgsl"))?;
        let finish = build("detail/finish", include_str!("shaders/finish.wgsl"))?;
        let places = u64::from(target.width) * u64::from(target.height);
        let [points, sums, shifts, ready] = [
            u64::from(tiles.grid.places()) * 16,
            places * 16,
            u64::from(cells[0]) * u64::from(cells[1]) * 16,
            places * Format::Rgba16Float.bytes_per_pixel() as u64,
        ];
        gpu.make_room(points + sums + shifts + ready)?;
        let storage = |bytes| gpu.create_storage(Purpose::Tensor, bytes);
        Ok(Self {
            session: Session::new(gpu, model.network.clone())?,
            model,
            cut,
            lay,
            tint,
            finish,
            points: storage(points)?,
            sums: storage(sums)?,
            shifts: storage(shifts)?,
            ready: storage(ready)?,
            tiles,
            size,
            target,
            cells,
            last: None,
        })
    }

    /// Режет плитку. Перед первой сумма обнуляется.
    fn cut(&self, gpu: &Gpu, picture: &Texture, tile: usize) -> Result<Submission> {
        let mut recorder = gpu.recorder()?;
        if let Some(last) = self.last {
            recorder.after(last);
        }
        if tile == 0 {
            recorder.clear_buffer(&self.sums);
        }
        recorder.dispatch(&Dispatch {
            pipeline: &self.cut,
            textures: &[picture],
            buffers: &[&self.points],
            parameters: bytemuck::bytes_of(&self.tiles.corners[tile]),
            groups: groups(self.tiles.grid.width, self.tiles.grid.height),
        })?;
        Ok(recorder.submit()?)
    }

    /// Где в готовом кадре начинается плитка и сколько точек она может занять.
    fn seat(&self, [x, y]: [u32; 2]) -> ([u32; 2], [u32; 2]) {
        let seat = |at: u32, tile: u32, from: u32, to: u32| {
            let scaled = |at: u32| u64::from(at) * u64::from(to) / u64::from(from);
            // Не дальше края кадра, а он помещается в `u32`.
            (
                scaled(at) as u32,
                (scaled(at + tile) + 1 - scaled(at)) as u32,
            )
        };
        let grid = self.tiles.grid;
        let across = seat(x, grid.width, self.size.width, self.target.width);
        let down = seat(y, grid.height, self.size.height, self.target.height);
        ([across.0, down.0], [across.1, down.1])
    }

    /// Собирает кадр из суммы плиток.
    fn finish(&self, gpu: &Gpu, given: &Texture) -> Result<Detailed> {
        let picture = gpu.create_texture(Purpose::Picture, self.target, Format::Rgba16Float)?;
        let mut recorder = gpu.recorder()?;
        if let Some(last) = self.last {
            recorder.after(last);
        }
        recorder.dispatch(&Dispatch {
            pipeline: &self.tint,
            textures: &[given],
            buffers: &[&self.sums, &self.shifts],
            parameters: &[],
            groups: [self.cells[0], self.cells[1], 1],
        })?;
        recorder.dispatch(&Dispatch {
            pipeline: &self.finish,
            textures: &[given],
            buffers: &[&self.sums, &self.shifts, &self.ready],
            parameters: &[],
            groups: groups(self.target.width, self.target.height),
        })?;
        recorder.fill_from(&picture, whole(&self.ready))?;
        Ok(Detailed {
            picture,
            ready: recorder.submit()?,
        })
    }
}

const fn groups(width: u32, height: u32) -> [u32; 3] {
    [width.div_ceil(GROUP), height.div_ceil(GROUP), 1]
}

const fn whole(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

struct Prepare(Order);

impl Job for Prepare {
    type Output = Table;

    fn step(&mut self, desk: &Desk) -> Result<Step<Table>> {
        let Order {
            network,
            size,
            target,
            ..
        } = self.0;
        if [size, target]
            .iter()
            .any(|size| size.width == 0 || size.height == 0)
        {
            return Err(fault(format!("кадр {size:?}, а готовый {target:?}")));
        }
        let tiles = Tiles::over(size);
        let sides = [tiles.grid.width, tiles.grid.height];
        let model = desk.model::<DetailModel>(&(network, sides))?;
        Table::new(desk.gpu(), model, tiles, self.0).map(Step::Done)
    }
}

struct Enlarge {
    table: Arc<Mutex<Table>>,
    picture: Texture,
    tile: usize,
    portion: usize,
}

impl Job for Enlarge {
    type Output = Detailed;

    fn step(&mut self, desk: &Desk) -> Result<Step<Detailed>> {
        // Кадры идут по одному, поэтому замок свободен. Брошенный на полпути кадр ничего не портит: следующий
        // начинает сумму заново.
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let table = &mut *table;
        let tiles = table.tiles.corners.len();
        if self.tile == tiles {
            let detailed = table.finish(desk.gpu(), &self.picture)?;
            table.last = Some(detailed.ready);
            return Ok(Step::Done(detailed));
        }
        if self.portion == 0 {
            table.last = Some(table.cut(desk.gpu(), &self.picture, self.tile)?);
        }
        let mut computation = desk.gpu().computation()?;
        if let Some(last) = table.last {
            computation.after(last);
        }
        let given = [(table.model.picture, Input::Buffer(whole(&table.points)))];
        let inputs: &[_] = if self.portion == 0 { &given } else { &[] };
        table
            .session
            .run_portion(&mut computation, self.portion, inputs)?;
        let portions = table.model.network.portions();
        let done = (self.tile * portions + self.portion + 1) as f32;
        self.portion += 1;
        if self.portion == portions {
            let answer = table.session.rows(table.model.answer);
            let corner = table.tiles.corners[self.tile];
            let (first, extent) = table.seat(corner);
            computation.dispatch(&Dispatch {
                pipeline: &table.lay,
                textures: &[],
                buffers: &[answer.buffer, &table.sums],
                parameters: bytemuck::bytes_of(&[corner, first]),
                groups: groups(extent[0], extent[1]),
            })?;
            self.portion = 0;
            self.tile += 1;
        }
        let submission = computation.submit()?;
        table.last = Some(submission);
        Ok(Step::Working {
            submission,
            progress: done / (tiles * portions + 1) as f32,
        })
    }
}
