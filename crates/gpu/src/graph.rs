//! Граф кадра. Тот, кто собирает кадр, перечисляет проходы и холсты; граф сам решает, что
//! выполнять и какая память для этого нужна:
//!
//! - проход, результат которого никто не прочтёт, пропускается;
//! - холсты, которые не нужны одновременно, занимают одну и ту же память;
//! - память остаётся в запасе и служит следующим кадрам;
//! - долгий проход рисуется полосами, и каждая уходит видеокарте отдельно: драйвер сбрасывает
//!   видеокарту, если одна отправка занимает её слишком надолго.
//!
//! Вычисление кадра — такой же шаг: оно заполняет буфер, из которого потом рисуют. Если рисовать из
//! него некому, оно пропускается.
//!
//! Барьеры между проходами расставляет `Recorder`.
use crate::{
    buffer::Buffer,
    compute::{BufferUse, ComputePipeline, Dispatch},
    error::{GpuError, Result},
    memory::Purpose,
    pipeline::Pipeline,
    queue::{Gpu, Submission},
    recorder::{Load, Recorder, Scissor},
    texture::{Format, Sampler, Size, Texture},
};
use std::{
    any::Any,
    num::NonZeroU32,
    sync::{Arc, Mutex},
};

/// Картинка внутри графа: временный холст или готовая текстура.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Image(usize);

/// Один проход.
pub struct Draw {
    /// Подпись для профайлера.
    pub label: String,
    pub pipeline: Pipeline,
    pub target: Image,
    pub load: Load,
    /// Текстуры по порядку их номеров в шейдере.
    pub inputs: Vec<Image>,
    pub sampler: Sampler,
    /// Параметры шейдера целиком.
    pub parameters: Vec<u8>,
    pub vertices: u32,
    /// Сколько раз повторить эти вершины одной командой.
    pub copies: NonZeroU32,
    /// Буферы с данными по порядку их номеров в шейдере.
    pub buffers: Vec<Buffer>,
    /// На сколько полос разрезать проход. Больше строк холста полос не бывает.
    pub bands: NonZeroU32,
}

impl Draw {
    /// Проход рисуется целиком, вместе с соседними.
    pub const WHOLE: NonZeroU32 = NonZeroU32::MIN;
    /// Фигуры рисуются по одному разу.
    pub const ONCE: NonZeroU32 = NonZeroU32::MIN;
}

/// Вычисление внутри кадра. Его результат остаётся в видеопамяти.
pub struct Compute {
    /// Подпись для профайлера.
    pub label: String,
    pub pipeline: ComputePipeline,
    /// Текстуры по порядку их номеров в шейдере.
    pub inputs: Vec<Image>,
    /// Буферы по порядку номеров; какие из них заполняются, знает сам шейдер.
    pub buffers: Vec<Buffer>,
    pub parameters: Vec<u8>,
    /// Сколько групп запустить по каждой оси.
    pub groups: [u32; 3],
}

impl Compute {
    fn filled(&self) -> impl Iterator<Item = &Buffer> {
        let uses = &self.pipeline.interface().buffers;
        self.buffers
            .iter()
            .zip(uses)
            .filter(|(_, usage)| **usage == BufferUse::Writes)
            .map(|(buffer, _)| buffer)
    }
}

enum Source {
    Transient { size: Size, format: Format },
    External(Texture),
}

enum Step {
    Draw(Draw),
    Clear { target: Image, color: [f32; 4] },
    Compute(Compute),
}

impl Step {
    /// Куда шаг рисует. Вычисление картинок не трогает.
    fn target(&self) -> Option<Image> {
        match self {
            Self::Draw(draw) => Some(draw.target),
            Self::Clear { target, .. } => Some(*target),
            Self::Compute(_) => None,
        }
    }

    /// Буферы, которые шаг держит в руках.
    fn buffers(&self) -> &[Buffer] {
        match self {
            Self::Draw(draw) => &draw.buffers,
            Self::Compute(compute) => &compute.buffers,
            Self::Clear { .. } => &[],
        }
    }

    fn inputs(&self) -> &[Image] {
        match self {
            Self::Draw(draw) => &draw.inputs,
            Self::Compute(compute) => &compute.inputs,
            Self::Clear { .. } => &[],
        }
    }

    /// Прежнее содержимое цели этому проходу не нужно.
    fn starts_afresh(&self) -> bool {
        match self {
            Self::Draw(draw) => matches!(draw.load, Load::Clear(_)),
            Self::Clear { .. } => true,
            Self::Compute(_) => false,
        }
    }
}

/// Описание кадра. Видеокарта ничего не делает, пока его не выполнят.
#[derive(Default)]
pub struct Graph {
    images: Vec<Source>,
    steps: Vec<Step>,
    /// Буферы, которые прочтут следующие кадры.
    held: Vec<Buffer>,
    resources: Vec<Box<dyn Any + Send>>,
}

/// Что вышло из графа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphReport {
    /// Последняя отправка: закончена она — закончен и кадр.
    pub submission: Submission,
    /// Сколько всего отправок занял кадр.
    pub submissions: u32,
    pub executed: usize,
    /// Проходы, результат которых никому не понадобился.
    pub skipped: usize,
    /// Холстов описано и текстур под них занято.
    pub canvases: usize,
    pub textures: usize,
}

impl Graph {
    /// Временный холст. После кадра его память уходит в запас.
    pub fn canvas(&mut self, size: Size, format: Format) -> Image {
        // Пустых текстур не бывает: одна точка ничего не испортит.
        let size = Size::new(size.width.max(1), size.height.max(1));
        self.add(Source::Transient { size, format })
    }

    /// Готовая текстура: источник или цель, которая переживёт кадр.
    pub fn external(&mut self, texture: &Texture) -> Image {
        self.add(Source::External(texture.clone()))
    }

    fn add(&mut self, source: Source) -> Image {
        self.images.push(source);
        Image(self.images.len() - 1)
    }

    pub fn size(&self, image: Image) -> Size {
        match &self.images[image.0] {
            Source::Transient { size, .. } => *size,
            Source::External(texture) => texture.size(),
        }
    }

    pub fn format(&self, image: Image) -> Format {
        match &self.images[image.0] {
            Source::Transient { format, .. } => *format,
            Source::External(texture) => texture.format(),
        }
    }

    pub fn draw(&mut self, draw: Draw) {
        self.steps.push(Step::Draw(draw));
    }

    /// Добавляет вычисление. Оно выполнится, только если заполненный им буфер прочтёт нужный
    /// проход, стоящий позже.
    pub fn compute(&mut self, compute: Compute) {
        self.steps.push(Step::Compute(compute));
    }

    /// Буфер переживёт этот граф: его заполняют, даже если здесь из него никто не рисует.
    pub fn hold(&mut self, buffer: &Buffer) {
        self.held.push(buffer.clone());
    }

    pub fn clear(&mut self, target: Image, color: [f32; 4]) {
        self.steps.push(Step::Clear { target, color });
    }

    /// Держит `resource`, пока видеокарта не закончит кадр.
    pub fn keep(&mut self, resource: impl Any + Send) {
        self.resources.push(Box::new(resource));
    }

    /// Какие проходы нужны. Идём с конца: нужен тот, кто рисует в готовую текстуру или в холст,
    /// который прочтёт нужный проход. Вычисление нужно, если нужный шаг читает его буфер.
    fn needed(&self) -> Vec<bool> {
        let mut wanted: Vec<bool> = self
            .images
            .iter()
            .map(|source| matches!(source, Source::External(_)))
            .collect();
        let mut wanted_buffers: Vec<&Buffer> = self.held.iter().collect();
        let mut needed = vec![false; self.steps.len()];
        for (step, needed) in self.steps.iter().zip(&mut needed).rev() {
            *needed = match step {
                Step::Compute(compute) => compute
                    .filled()
                    .any(|buffer| wanted_buffers.contains(&buffer)),
                Step::Draw(Draw { target, .. }) | Step::Clear { target, .. } => wanted[target.0],
            };
            if !*needed {
                continue;
            }
            if let Some(target) = step.target().filter(|_| step.starts_afresh()) {
                // Всё, что нарисовано сюда раньше, этот проход сотрёт.
                wanted[target.0] = false;
            }
            for input in step.inputs() {
                wanted[input.0] = true;
            }
            // Вычисление бывает дописывает буфер, поэтому нужны и те, кто заполнял его раньше.
            wanted_buffers.extend(step.buffers());
        }
        needed
    }

    /// Выполняет нужные проходы. `finish` дописывает своё в конец той же записи: например,
    /// возвращает поверхность кодеру.
    pub fn run(
        self,
        gpu: &Gpu,
        pool: &mut CanvasPool,
        finish: impl FnOnce(&mut Recorder),
    ) -> Result<GraphReport> {
        let needed = self.needed();
        let mut last_use = vec![None; self.images.len()];
        for (index, step) in self
            .steps
            .iter()
            .enumerate()
            .filter(|(index, _)| needed[*index])
        {
            for image in step.inputs().iter().copied().chain(step.target()) {
                last_use[image.0] = Some(index);
            }
        }
        let mut tapes = Tapes::start(gpu, self.resources)?;
        let mut placed: Vec<Option<Texture>> = self
            .images
            .iter()
            .map(|source| match source {
                Source::External(texture) => Some(texture.clone()),
                Source::Transient { .. } => None,
            })
            .collect();
        let mut canvases = 0;
        let mut taken = Vec::new();
        for (index, step) in self
            .steps
            .iter()
            .enumerate()
            .filter(|(index, _)| needed[*index])
        {
            let target = step.target();
            if let Some(target) = target
                && let (None, Source::Transient { size, format }) =
                    (&placed[target.0], &self.images[target.0])
            {
                if !step.starts_afresh() {
                    // В памяти холста лежит чужая прежняя картинка: поверх неё рисовать нельзя.
                    return Err(GpuError::failed(
                        "граф кадра",
                        "холст не очищен перед рисованием",
                    ));
                }
                let texture = pool.take(gpu, *size, *format)?;
                if !taken.contains(&texture) {
                    taken.push(texture.clone());
                }
                placed[target.0] = Some(texture);
                canvases += 1;
            }
            execute(&mut tapes, step, &placed)?;
            // Холст больше никому не нужен: его память может занять следующий.
            for image in step.inputs().iter().copied().chain(target) {
                if last_use[image.0] == Some(index)
                    && matches!(self.images[image.0], Source::Transient { .. })
                    && let Some(texture) = placed[image.0].take()
                {
                    pool.give_back(texture);
                }
            }
        }
        finish(&mut tapes.recorder);
        let executed = needed.iter().filter(|needed| **needed).count();
        let report = GraphReport {
            submissions: tapes.sent + 1,
            submission: tapes.recorder.submit()?,
            executed,
            skipped: self.steps.len() - executed,
            canvases,
            textures: taken.len(),
        };
        pool.end_frame();
        Ok(report)
    }
}

/// Записи одного кадра: их больше одной, только если в нём есть долгие проходы.
struct Tapes<'a> {
    gpu: &'a Gpu,
    recorder: Recorder,
    /// Записи отправляются по очереди, и ресурсы кадра обязаны дождаться последней.
    resources: Arc<Mutex<Vec<Box<dyn Any + Send>>>>,
    sent: u32,
}

impl<'a> Tapes<'a> {
    fn start(gpu: &'a Gpu, resources: Vec<Box<dyn Any + Send>>) -> Result<Self> {
        let resources = Arc::new(Mutex::new(resources));
        Ok(Self {
            recorder: Self::recorder(gpu, &resources)?,
            gpu,
            resources,
            sent: 0,
        })
    }

    fn recorder(gpu: &Gpu, resources: &Arc<Mutex<Vec<Box<dyn Any + Send>>>>) -> Result<Recorder> {
        let mut recorder = gpu.recorder()?;
        recorder.keep(resources.clone());
        Ok(recorder)
    }

    /// Отправляет записанное и начинает новую запись.
    fn send(&mut self) -> Result<()> {
        let next = Self::recorder(self.gpu, &self.resources)?;
        std::mem::replace(&mut self.recorder, next).submit()?;
        self.sent += 1;
        Ok(())
    }
}

/// Полосы холста сверху вниз: вместе они закрывают его ровно один раз.
fn bands(size: Size, count: NonZeroU32) -> impl Iterator<Item = Scissor> {
    let count = count.get().min(size.height).max(1);
    let edge = move |number: u32| {
        // Высота холста и число полос помещаются в u32, а их произведение — не всегда.
        (u64::from(size.height) * u64::from(number) / u64::from(count)) as u32
    };
    (0..count).map(move |number| Scissor {
        x: 0,
        y: edge(number),
        width: size.width,
        height: edge(number + 1) - edge(number),
    })
}

fn execute(tapes: &mut Tapes<'_>, step: &Step, placed: &[Option<Texture>]) -> Result<()> {
    let find = |image: &Image| {
        placed[image.0]
            .as_ref()
            .ok_or_else(|| GpuError::failed("граф кадра", "проход читает пустой холст"))
    };
    match step {
        Step::Clear { target, color } => tapes.recorder.clear(find(target)?, *color),
        Step::Compute(compute) => {
            let textures = compute
                .inputs
                .iter()
                .map(find)
                .collect::<Result<Vec<_>>>()?;
            let recorder = &mut tapes.recorder;
            let span = recorder.begin_span(&compute.label);
            recorder.dispatch(&Dispatch {
                pipeline: &compute.pipeline,
                textures: &textures,
                buffers: &compute.buffers.iter().collect::<Vec<_>>(),
                parameters: &compute.parameters,
                groups: compute.groups,
            })?;
            recorder.end_span(span);
        }
        Step::Draw(draw) => {
            let buffers: Vec<_> = draw.buffers.iter().collect();
            let inputs = draw.inputs.iter().map(find).collect::<Result<Vec<_>>>()?;
            let target = find(&draw.target)?;
            if inputs.contains(&target) {
                return Err(GpuError::failed("граф кадра", "проход читает свою же цель"));
            }
            let is_long = draw.bands > Draw::WHOLE;
            if is_long {
                // Соседние проходы не должны добавлять своё время к полосе.
                tapes.send()?;
            }
            for (number, band) in bands(target.size(), draw.bands).enumerate() {
                // Первая полоса готовит весь холст, остальные дорисовывают его.
                let load = if number == 0 { draw.load } else { Load::Keep };
                let recorder = &mut tapes.recorder;
                let span = recorder.begin_span(&draw.label);
                recorder.prepare_buffers(&buffers);
                let mut pass = recorder.pass(target, load, &inputs);
                pass.set_scissor(band);
                pass.set_pipeline(&draw.pipeline);
                pass.bind(&inputs, draw.sampler)?;
                pass.set_parameters(&draw.parameters)?;
                pass.bind_buffers(&buffers)?;
                pass.draw_copies(draw.vertices, draw.copies);
                drop(pass);
                recorder.end_span(span);
                if is_long {
                    tapes.send()?;
                }
            }
        }
    }
    Ok(())
}

/// Запас холстов. Возвращённый холст можно занимать сразу: видеокарта выполняет работу по
/// порядку, а барьер не даст новой записи обогнать прежнее чтение.
#[derive(Default)]
pub struct CanvasPool {
    free: Vec<Spare>,
    frame: u64,
}

struct Spare {
    texture: Texture,
    used_at: u64,
}

/// Сколько кадров холст лежит без дела, прежде чем его память освободится.
const KEEP_FRAMES: u64 = 30;

impl CanvasPool {
    fn take(&mut self, gpu: &Gpu, size: Size, format: Format) -> Result<Texture> {
        let fits = |spare: &Spare| spare.texture.size() == size && spare.texture.format() == format;
        match self.free.iter().position(fits) {
            Some(index) => Ok(self.free.swap_remove(index).texture),
            None => gpu.create_texture(Purpose::Canvas, size, format),
        }
    }

    fn give_back(&mut self, texture: Texture) {
        self.free.push(Spare {
            texture,
            used_at: self.frame,
        });
    }

    fn end_frame(&mut self) {
        self.frame += 1;
        let frame = self.frame;
        self.free
            .retain(|spare| frame - spare.used_at <= KEEP_FRAMES);
    }

    /// Отдаёт весь запас: например, когда проигрывание остановлено.
    pub fn clear(&mut self) {
        self.free.clear();
    }
}
