//! [`Gpu`]: единственный путь к видеокарте. Отправляет записи и помнит, что ещё не дорисовано.
use crate::{
    buffer::Buffer,
    device::{Device, SurfaceParts, WindowHandles},
    error::{GpuError, Result, Stage},
    memory::Purpose,
    pipeline::{Pipeline, PipelineSpec},
    recorder::{Commands, Recorder},
    texture::{Format, Region, Sampler, Size, Texture},
    timing::{Stopwatch, Timing},
    validation::Validation,
};
use ash::vk;
use std::{
    any::Any,
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// Номер отправленной работы: по нему можно дождаться её конца.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Submission(pub(crate) u64);

/// Копия дешёвая: устройство и очередь одни на всех. Работать можно из любого потока.
#[derive(Clone)]
pub struct Gpu(Arc<Inner>);

struct Inner {
    /// Работа, которую видеокарта ещё читает. Опустошается раньше остальных полей.
    in_flight: Mutex<VecDeque<InFlight>>,
    /// Отработавшие буферы команд для следующих записей.
    idle: Mutex<Vec<Commands>>,
    samplers: Mutex<HashMap<Sampler, vk::Sampler>>,
    queue: Mutex<Queue>,
    /// Счётчик, который видеокарта поднимает до номера каждой законченной отправки.
    progress: vk::Semaphore,
    lost: Mutex<Option<String>>,
    profiling: AtomicBool,
    /// Готовые замеры, которые ещё никто не забрал.
    timings: Mutex<VecDeque<Timing>>,
    device: Arc<Device>,
}

/// Vulkan разрешает работать с очередью только одному потоку за раз.
struct Queue {
    raw: vk::Queue,
    last: u64,
}

struct InFlight {
    submission: Submission,
    commands: Commands,
    stopwatch: Option<Stopwatch>,
    resources: Resources,
}

/// Всё, что обязано дожить до конца работы видеокарты.
pub(crate) type Resources = Vec<Box<dyn Any + Send>>;

/// Больше замеров не копим: забытый профайлер не должен съедать память.
const MAX_TIMINGS: usize = 120;

/// Сигналы между показом окна и отправкой.
#[derive(Clone, Copy)]
pub(crate) struct WindowSignals {
    /// Система показа освободила картинку окна.
    pub(crate) acquired: vk::Semaphore,
    /// Кадр дорисован, его можно показывать.
    pub(crate) rendered: vk::Semaphore,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под замками только списки и номера: паника соседа их не портит.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Gpu {
    /// Открывает видеокарту без окна: для экспорта и проверок.
    pub fn headless(validation: Validation) -> Result<Self> {
        Self::open(validation, None).map(|(gpu, _)| gpu)
    }

    pub(crate) fn open(
        validation: Validation,
        window: Option<&WindowHandles>,
    ) -> Result<(Self, Option<SurfaceParts>)> {
        let (device, surface) = Device::open(validation, window)?;
        let mut kind =
            vk::SemaphoreTypeCreateInfo::default().semaphore_type(vk::SemaphoreType::TIMELINE);
        let info = vk::SemaphoreCreateInfo::default().push_next(&mut kind);
        // SAFETY: устройство живо; освобождает `Inner::drop`.
        let progress =
            unsafe { device.raw.create_semaphore(&info, None) }.stage("счётчик готовности")?;
        // SAFETY: очередь с этим номером запрошена при открытии устройства.
        let raw = unsafe { device.raw.get_device_queue(device.family, 0) };
        let inner = Inner {
            in_flight: Mutex::default(),
            idle: Mutex::default(),
            samplers: Mutex::default(),
            queue: Mutex::new(Queue { raw, last: 0 }),
            progress,
            lost: Mutex::new(None),
            profiling: AtomicBool::new(false),
            timings: Mutex::default(),
            device,
        };
        Ok((Self(Arc::new(inner)), surface))
    }

    pub(crate) fn device(&self) -> &Arc<Device> {
        &self.0.device
    }

    /// Название видеокарты.
    pub fn name(&self) -> &str {
        &self.0.device.name
    }

    /// Наибольшая сторона текстуры.
    pub fn max_texture_side(&self) -> u32 {
        self.0.device.limits.max_image_dimension2_d
    }

    /// Причина, по которой видеокарта потеряна. После этого рисовать ею нельзя.
    pub fn lost(&self) -> Option<String> {
        lock(&self.0.lost).clone()
    }

    /// Нарушения, найденные строгой проверкой. Без неё список пуст.
    pub fn complaints(&self) -> Vec<String> {
        self.0.device.complaints.list()
    }

    /// Новая текстура. Содержимого в ней нет: первый проход обязан начаться с очистки.
    pub fn create_texture(&self, purpose: Purpose, size: Size, format: Format) -> Result<Texture> {
        Texture::create(&self.0.device, purpose, size, format)
    }

    pub fn create_pipeline(&self, spec: &PipelineSpec<'_>) -> Result<Pipeline> {
        Pipeline::create(&self.0.device, spec)
    }

    /// Буфер с вершинами или индексами; `parts` складываются подряд.
    pub fn create_geometry(&self, parts: &[&[u8]]) -> Result<Buffer> {
        Buffer::filled(&self.0.device, parts)
    }

    /// Загружает картинку процессора в новую текстуру. `stride` — байтов в строке источника.
    pub fn upload_texture(
        &self,
        purpose: Purpose,
        size: Size,
        format: Format,
        bytes: &[u8],
        stride: usize,
    ) -> Result<Texture> {
        let texture = self.create_texture(purpose, size, format)?;
        let mut recorder = self.recorder()?;
        let whole = Region { x: 0, y: 0, size };
        recorder.upload(&texture, whole, bytes, stride)?;
        recorder.submit()?;
        Ok(texture)
    }

    /// Начинает запись команд.
    pub fn recorder(&self) -> Result<Recorder> {
        let reused = lock(&self.0.idle).pop();
        let commands = match reused {
            Some(commands) => commands,
            None => Commands::create(&self.0.device)?,
        };
        Recorder::begin(self.clone(), commands)
    }

    pub(crate) fn sampler(&self, sampler: Sampler) -> Result<vk::Sampler> {
        let mut samplers = lock(&self.0.samplers);
        if let Some(raw) = samplers.get(&sampler) {
            return Ok(*raw);
        }
        let raw = sampler.create(&self.0.device.raw)?;
        samplers.insert(sampler, raw);
        Ok(raw)
    }

    /// Отправляет законченную запись. Ресурсы живут, пока видеокарта не закончит.
    pub(crate) fn submit(
        &self,
        commands: Commands,
        stopwatch: Option<Stopwatch>,
        resources: Resources,
        window: Option<WindowSignals>,
    ) -> Result<Submission> {
        let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(commands.buffer)];
        let waits: Vec<_> = window
            .iter()
            .map(|signals| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(signals.acquired)
                    .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            })
            .collect();
        let submission = {
            let mut queue = lock(&self.0.queue);
            let submission = Submission(queue.last + 1);
            let mut signals = vec![
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(self.0.progress)
                    .value(submission.0)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS),
            ];
            signals.extend(window.iter().map(|window| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(window.rendered)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            }));
            let info = [vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits)
                .command_buffer_infos(&buffers)
                .signal_semaphore_infos(&signals)];
            // SAFETY: очередь под замком; запись закончена, её ресурсы сохраняются ниже.
            unsafe {
                self.0
                    .device
                    .raw
                    .queue_submit2(queue.raw, &info, vk::Fence::null())
            }
            .stage("отправка работы")
            .inspect_err(|error| self.note_loss(error))?;
            queue.last = submission.0;
            // Под тем же замком: список обязан идти по порядку номеров.
            lock(&self.0.in_flight).push_back(InFlight {
                submission,
                commands,
                stopwatch,
                resources,
            });
            submission
        };
        self.collect()?;
        Ok(submission)
    }

    /// Освобождает ресурсы законченной работы. Не ждёт.
    pub fn collect(&self) -> Result<()> {
        // SAFETY: счётчик живёт вместе с `Inner`.
        let done = unsafe {
            self.0
                .device
                .raw
                .get_semaphore_counter_value(self.0.progress)
        }
        .stage("проверка готовности")
        .inspect_err(|error| self.note_loss(error))?;
        let mut finished = Vec::new();
        {
            let mut in_flight = lock(&self.0.in_flight);
            while in_flight
                .front()
                .is_some_and(|work| work.submission.0 <= done)
            {
                finished.extend(in_flight.pop_front());
            }
        }
        // Ресурсы уходят уже без замка: среди них бывают кадры чужих библиотек.
        for work in finished {
            let InFlight {
                submission,
                commands,
                stopwatch,
                resources,
            } = work;
            drop(resources);
            if let Some(stopwatch) = stopwatch {
                let timing = stopwatch.read(submission)?;
                let mut timings = lock(&self.0.timings);
                if timings.len() == MAX_TIMINGS {
                    timings.pop_front();
                }
                timings.push_back(timing);
            }
            commands.reset()?;
            lock(&self.0.idle).push(commands);
        }
        Ok(())
    }

    /// Включает замер времени проходов. Без него записи ничего не меряют.
    pub fn set_profiling(&self, profiling: bool) {
        self.0.profiling.store(profiling, Ordering::Relaxed);
    }

    pub(crate) fn is_profiling(&self) -> bool {
        self.0.profiling.load(Ordering::Relaxed)
    }

    /// Забирает замеры законченной работы, от старых к новым.
    pub fn take_timings(&self) -> Vec<Timing> {
        lock(&self.0.timings).drain(..).collect()
    }

    /// Ждёт конца работы и освобождает её ресурсы.
    pub fn wait(&self, submission: Submission, timeout: Duration) -> Result<()> {
        let semaphores = [self.0.progress];
        let values = [submission.0];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanoseconds = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: счётчик живёт вместе с `Inner`.
        unsafe { self.0.device.raw.wait_semaphores(&info, nanoseconds) }
            .stage("ожидание видеокарты")
            .inspect_err(|error| self.note_loss(error))?;
        self.collect()
    }

    /// Ждёт всю отправленную работу.
    pub fn wait_idle(&self, timeout: Duration) -> Result<()> {
        let last = Submission(lock(&self.0.queue).last);
        self.wait(last, timeout)
    }

    /// Даёт очередь одному потоку: показ кадра идёт через неё же.
    pub(crate) fn with_queue<T>(&self, action: impl FnOnce(vk::Queue) -> T) -> T {
        let queue = lock(&self.0.queue);
        action(queue.raw)
    }

    pub(crate) fn note_loss(&self, error: &GpuError) {
        if let GpuError::Lost(reason) = error {
            lock(&self.0.lost).get_or_insert_with(|| reason.clone());
        }
    }
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("Gpu").field(&self.name()).finish()
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: последний владелец: других потоков у очереди нет. Потерянная видеокарта
        // отвечает ошибкой, и тогда её работа тоже закончена.
        let idle = unsafe { self.device.raw.device_wait_idle() };
        if let Err(code) = idle {
            eprintln!("Видеокарта закрыта с ошибкой: {code}");
        }
        lock(&self.in_flight).clear();
        lock(&self.idle).clear();
        // SAFETY: видеокарта закончила, эти объекты больше никто не читает.
        unsafe {
            for (_, sampler) in lock(&self.samplers).drain() {
                self.device.raw.destroy_sampler(sampler, None);
            }
            self.device.raw.destroy_semaphore(self.progress, None);
        }
    }
}
