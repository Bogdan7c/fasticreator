//! Два соседних кадра и момент между ними → готовый кадр. Всё остаётся в видеопамяти.
use super::{model::BetweenModel, size::Look};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::{NeuralError, Result},
    picture::Grid,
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

/// Нарисованный кадр. Читать его можно после записи `ready`.
#[derive(Clone)]
pub struct Drawn {
    pub picture: Texture,
    pub ready: Submission,
}

/// Рисует кадры одного размера по одному: место для работы у них общее. Следующий заказывают после ответа на
/// прошлый.
pub struct Inbetweener {
    neural: Neural,
    table: Arc<Mutex<Table>>,
    size: Size,
}

impl Inbetweener {
    /// `size` — размер кадров, `longest` — в какой длинной стороне искать движение. Собирает сеть и ждёт её: окну
    /// так ждать нельзя, зовут это рабочие потоки.
    pub fn open(neural: Neural, size: Size, longest: u32) -> Result<Self> {
        let ready = neural.run(Urgency::Interactive, Prepare { size, longest });
        let table = ready.wait(LOADING).unwrap_or(Err(NeuralError::Stopped))?;
        Ok(Self {
            neural,
            table: Arc::new(Mutex::new(table)),
            size,
        })
    }

    /// Рисует кадр, который стоит между `first` и `second`: `moment` — какая доля пути пройдена. Цвета кадров
    /// закодированы, как в файле: красный, зелёный и синий от нуля до единицы. Не ждёт; брошенный талон отменяет
    /// счёт.
    pub fn draw(
        &self,
        urgency: Urgency,
        [first, second]: [&Texture; 2],
        moment: f32,
    ) -> Result<Ticket<Drawn>> {
        if [first, second]
            .iter()
            .any(|picture| picture.size() != self.size)
        {
            return Err(fault(format!(
                "кадры {:?} и {:?}, а ждали {:?}",
                first.size(),
                second.size(),
                self.size
            )));
        }
        let job = Draw {
            table: self.table.clone(),
            pictures: [first.clone(), second.clone()],
            moment: moment.clamp(0.0, 1.0),
            portion: 0,
        };
        Ok(self.neural.run(urgency, job))
    }
}

fn fault(reason: String) -> NeuralError {
    NeuralError::Network {
        network: "between".into(),
        reason,
    }
}

/// Рабочее место: сеть, её память и буферы одного кадра.
struct Table {
    model: Arc<BetweenModel>,
    session: Session,
    look: ComputePipeline,
    compose: ComputePipeline,
    whole: Grid,
    size: Size,
    /// Кадры в размере сети.
    pictures: [Buffer; 2],
    /// Готовый кадр, строка за строкой.
    points: Buffer,
    /// Последняя запись, которая трогала эти буферы: следующий кадр начинается после неё.
    last: Option<Submission>,
}

impl Table {
    fn new(gpu: &Gpu, model: Arc<BetweenModel>, look: Look, size: Size) -> Result<Self> {
        let Look { whole, frame } = look;
        let build = |label: &str, text: &str| {
            let wgsl = format!(
                "const WHOLE = vec2u({}u, {}u);\nconst FRAME = vec2u({}u, {}u);\n{text}",
                whole.width, whole.height, frame.width, frame.height
            );
            gpu.create_compute_pipeline(&ComputeSpec {
                label,
                wgsl: &wgsl,
                entry: "main",
            })
        };
        let seen = u64::from(whole.places()) * 16;
        let points = u64::from(size.width)
            * u64::from(size.height)
            * Format::Rgba16Float.bytes_per_pixel() as u64;
        gpu.make_room(seen * 2 + points)?;
        let storage = |bytes| gpu.create_storage(Purpose::Tensor, bytes);
        Ok(Self {
            session: Session::new(gpu, model.network.clone())?,
            model,
            look: build("between/look", include_str!("shaders/look.wgsl"))?,
            compose: build("between/compose", include_str!("shaders/compose.wgsl"))?,
            whole,
            size,
            pictures: [storage(seen)?, storage(seen)?],
            points: storage(points)?,
            last: None,
        })
    }

    /// Кладёт оба кадра в буферы.
    fn show(&self, gpu: &Gpu, pictures: &[Texture; 2]) -> Result<Submission> {
        let mut recorder = gpu.recorder()?;
        if let Some(last) = self.last {
            recorder.after(last);
        }
        let span = recorder.begin_span("Кадр между: взгляд на кадры");
        for (picture, points) in pictures.iter().zip(&self.pictures) {
            recorder.dispatch(&Dispatch {
                pipeline: &self.look,
                textures: &[picture],
                buffers: &[points],
                parameters: &[],
                groups: groups(self.whole.width, self.whole.height),
            })?;
        }
        recorder.end_span(span);
        Ok(recorder.submit()?)
    }

    /// Берёт точки с настоящих кадров там, где велела сеть.
    fn compose(
        &self,
        gpu: &Gpu,
        pictures: &[Texture; 2],
        moment: f32,
        counted: Submission,
    ) -> Result<Drawn> {
        let picture = gpu.create_texture(Purpose::Picture, self.size, Format::Rgba16Float)?;
        let mut recorder = gpu.recorder()?;
        recorder.after(counted);
        let span = recorder.begin_span("Кадр между: сборка");
        let [first, second] = pictures;
        recorder.dispatch(&Dispatch {
            pipeline: &self.compose,
            textures: &[first, second],
            buffers: &[
                self.session.rows(self.model.flow).buffer,
                self.session.rows(self.model.trust).buffer,
                &self.points,
            ],
            parameters: bytemuck::bytes_of(&[moment, asked_at(moment)]),
            groups: groups(self.size.width, self.size.height),
        })?;
        recorder.fill_from(&picture, whole(&self.points))?;
        recorder.end_span(span);
        Ok(Drawn {
            picture,
            ready: recorder.submit()?,
        })
    }
}

/// О каком моменте спросить сеть, чтобы нарисовать `moment`. Рядом с настоящим кадром она не замечает последних
/// точек пути и рисует сам этот кадр: движение вставало бы на нём и потом догоняло. Поэтому путь узнают чуть
/// дальше, а на место точки ставит сборка.
fn asked_at(moment: f32) -> f32 {
    // Не настройка: это свойство обученной сети, измеренное в `tests.rs`.
    const BLIND: f32 = 0.2;
    moment.clamp(BLIND, 1.0 - BLIND)
}

const fn whole(buffer: &Buffer) -> Slice<'_> {
    Slice { buffer, offset: 0 }
}

const fn groups(width: u32, height: u32) -> [u32; 3] {
    [width.div_ceil(GROUP), height.div_ceil(GROUP), 1]
}

struct Prepare {
    size: Size,
    longest: u32,
}

impl Job for Prepare {
    type Output = Table;

    fn step(&mut self, desk: &Desk) -> Result<Step<Table>> {
        if self.size.width == 0 || self.size.height == 0 {
            return Err(fault(format!("кадр {:?}", self.size)));
        }
        let look = Look::at(self.size, self.longest);
        let model = desk.model::<BetweenModel>(&(look.whole.width, look.whole.height))?;
        Table::new(desk.gpu(), model, look, self.size).map(Step::Done)
    }
}

struct Draw {
    table: Arc<Mutex<Table>>,
    pictures: [Texture; 2],
    moment: f32,
    portion: usize,
}

impl Job for Draw {
    type Output = Drawn;

    fn step(&mut self, desk: &Desk) -> Result<Step<Drawn>> {
        // Кадры идут по одному, поэтому замок свободен. Брошенный на полпути кадр ничего не портит: следующий
        // заполняет буферы заново.
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let table = &mut *table;
        let portions = table.model.network.portions();
        if self.portion == portions {
            let counted = table
                .last
                .ok_or_else(|| fault("кадр собирают до счёта".into()))?;
            let drawn = table.compose(desk.gpu(), &self.pictures, self.moment, counted)?;
            table.last = Some(drawn.ready);
            return Ok(Step::Done(drawn));
        }
        let shown = if self.portion == 0 {
            Some(table.show(desk.gpu(), &self.pictures)?)
        } else {
            None
        };
        let mut computation = desk.gpu().computation()?;
        let moment = [asked_at(self.moment); 4];
        let [first, second] = table.model.pictures;
        let given = [
            (first, Input::Buffer(whole(&table.pictures[0]))),
            (second, Input::Buffer(whole(&table.pictures[1]))),
            (table.model.moment, Input::Numbers(&moment)),
        ];
        let inputs: &[_] = if let Some(shown) = shown {
            computation.after(shown);
            &given
        } else {
            &[]
        };
        table
            .session
            .run_portion(&mut computation, self.portion, inputs)?;
        self.portion += 1;
        let submission = computation.submit()?;
        table.last = Some(submission);
        Ok(Step::Working {
            submission,
            progress: self.portion as f32 / (portions + 1) as f32,
        })
    }
}
