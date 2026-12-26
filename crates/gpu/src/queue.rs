//! [`Gpu`]: единственный путь к видеокарте. Отправляет записи и помнит, что ещё не готово.
use crate::{
    buffer::Buffer,
    device::{Device, SurfaceParts, WindowHandles},
    error::{GpuError, Result, Stage},
    lane::{Lane, LaneState},
    memory::Purpose,
    pipeline::{Pipeline, PipelineSpec},
    recorder::Recorder,
    tape::{Commands, Tape},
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

/// Отправленная работа: по ней можно дождаться конца.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Submission {
    pub(crate) lane: Lane,
    /// Номера растут отдельно в каждой полосе.
    pub(crate) number: u64,
}

/// Копия дешёвая: устройство и очереди одни на всех. Работать можно из любого потока.
#[derive(Clone)]
pub struct Gpu(Arc<Inner>);

struct Inner {
    /// Опустошаются раньше остальных полей: в них лежат ресурсы незаконченной работы.
    picture: LaneState,
    background: LaneState,
    samplers: Mutex<HashMap<Sampler, vk::Sampler>>,
    lost: Mutex<Option<String>>,
    profiling: AtomicBool,
    /// Готовые замеры, которые ещё никто не забрал.
    timings: Mutex<VecDeque<Timing>>,
    device: Arc<Device>,
}

impl Inner {
    fn lane(&self, lane: Lane) -> &LaneState {
        match lane {
            Lane::Picture => &self.picture,
            Lane::Background => &self.background,
        }
    }
}

pub(crate) struct InFlight {
    submission: Submission,
    commands: Commands,
    stopwatch: Option<Stopwatch>,
    resources: Resources,
}

/// Всё, что обязано дожить до конца работы видеокарты.
pub(crate) type Resources = Vec<Box<dyn Any + Send>>;

/// Законченная запись, готовая к отправке.
pub(crate) struct Departure {
    pub(crate) commands: Commands,
    pub(crate) stopwatch: Option<Stopwatch>,
    pub(crate) resources: Resources,
    /// Чью работу дождаться сначала.
    pub(crate) after: Vec<Submission>,
    pub(crate) window: Option<WindowSignals>,
}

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
        let places = device.queues;
        // SAFETY: обе очереди запрошены при открытии устройства.
        let queue = |lane| unsafe {
            let place = places.of(lane);
            device.raw.get_device_queue(place.family, place.index)
        };
        let shared = Arc::new(Mutex::new(queue(Lane::Picture)));
        let background = if places.background == places.picture {
            shared.clone()
        } else {
            Arc::new(Mutex::new(queue(Lane::Background)))
        };
        let inner = Inner {
            picture: LaneState::open(&device, shared)?,
            background: LaneState::open(&device, background)?,
            samplers: Mutex::default(),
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

    /// Название видеокарты вместе с версией драйвера: сменилось хоть одно — и проверенный
    /// шейдер может повести себя иначе.
    pub fn card(&self) -> String {
        let device = &self.0.device;
        format!("{} driver {:x}", device.name, device.driver_version)
    }

    /// Рисует процессор, а не видеокарта: зависание здесь никому не мешает.
    pub fn is_software(&self) -> bool {
        self.0.device.is_software
    }

    /// Наибольшая сторона текстуры.
    pub fn max_texture_side(&self) -> u32 {
        self.0.device.limits.max_image_dimension2_d
    }

    /// Причина, по которой видеокарта потеряна. После этого рисовать ею нельзя.
    pub fn lost(&self) -> Option<String> {
        lock(&self.0.lost).clone()
    }

    /// Сколько байтов видеокарта отдала процессору за всё время. Состояние расчётов сюда попадать не должно.
    pub fn told_processor(&self) -> u64 {
        self.0.device.told_processor.load(Ordering::Relaxed)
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

    /// Начинает запись кадра.
    pub fn recorder(&self) -> Result<Recorder> {
        self.tape(Lane::Picture).map(Recorder::new)
    }

    pub(crate) fn tape(&self, lane: Lane) -> Result<Tape> {
        let reused = lock(&self.0.lane(lane).idle).pop();
        let commands = match reused {
            Some(commands) => commands,
            None => Commands::create(&self.0.device, lane)?,
        };
        Tape::begin(self.clone(), commands)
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
    pub(crate) fn submit(&self, departure: Departure) -> Result<Submission> {
        let Departure {
            commands,
            stopwatch,
            resources,
            after,
            window,
        } = departure;
        let lane = commands.lane;
        let state = self.0.lane(lane);
        let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(commands.buffer)];
        let mut waits: Vec<_> = after
            .iter()
            .map(|earlier| self.0.lane(earlier.lane).wait_info(*earlier))
            .collect();
        waits.extend(window.iter().map(|signals| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(signals.acquired)
                .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
        }));
        let submission = {
            let mut last = lock(&state.last);
            let submission = Submission {
                lane,
                number: *last + 1,
            };
            let mut signals = vec![state.wait_info(submission)];
            signals.extend(window.iter().map(|window| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(window.rendered)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            }));
            let info = [vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits)
                .command_buffer_infos(&buffers)
                .signal_semaphore_infos(&signals)];
            let queue = lock(&state.queue);
            // SAFETY: очередь под замком; запись закончена, её ресурсы сохраняются ниже.
            unsafe {
                self.0
                    .device
                    .raw
                    .queue_submit2(*queue, &info, vk::Fence::null())
            }
            .stage("отправка работы")
            .inspect_err(|error| self.note_loss(error))?;
            drop(queue);
            *last = submission.number;
            // Под замком номера: список обязан идти по порядку.
            lock(&state.in_flight).push_back(InFlight {
                submission,
                commands,
                stopwatch,
                resources,
            });
            submission
        };
        self.tidy();
        Ok(submission)
    }

    /// Попутная уборка после отправки. Работа уже ушла, поэтому неудача уборки не повод
    /// отвечать отказом: потерю видеокарты запомнит [`Self::note_loss`].
    fn tidy(&self) {
        for lane in Lane::ALL {
            let state = self.0.lane(lane);
            // Полосу уже убирает другой поток: ждать его здесь незачем.
            let Ok(releasing) = state.releasing.try_lock() else {
                continue;
            };
            if let Err(error) = self.collect_lane(state, &releasing) {
                eprintln!("Законченная работа видеокарты убрана с ошибкой: {error}");
            }
        }
    }

    /// Освобождает ресурсы законченной работы. Видеокарту не ждёт, а соседний поток, который
    /// уже занят тем же, дожидается: после ответа ресурсы точно уничтожены.
    pub fn collect(&self) -> Result<()> {
        for lane in Lane::ALL {
            let state = self.0.lane(lane);
            self.collect_lane(state, &lock(&state.releasing))?;
        }
        Ok(())
    }

    fn collect_lane(&self, state: &LaneState, _releasing: &MutexGuard<'_, ()>) -> Result<()> {
        let done = state
            .done(&self.0.device)
            .inspect_err(|error| self.note_loss(error))?;
        let mut finished = Vec::new();
        {
            let mut in_flight = lock(&state.in_flight);
            while in_flight
                .front()
                .is_some_and(|work| work.submission.number <= done)
            {
                finished.extend(in_flight.pop_front());
            }
        }
        // Ресурсы уходят уже без замка списка: среди них бывают кадры чужих библиотек.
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
            lock(&state.idle).push(commands);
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

    /// Закончила ли видеокарта эту работу. Не ждёт.
    pub fn is_finished(&self, submission: Submission) -> Result<bool> {
        let done = self
            .0
            .lane(submission.lane)
            .done(&self.0.device)
            .inspect_err(|error| self.note_loss(error))?;
        Ok(submission.number <= done)
    }

    /// Ждёт конца работы и освобождает её ресурсы.
    pub fn wait(&self, submission: Submission, timeout: Duration) -> Result<()> {
        let semaphores = [self.0.lane(submission.lane).progress];
        let values = [submission.number];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanoseconds = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // SAFETY: счётчик живёт вместе с полосой.
        unsafe { self.0.device.raw.wait_semaphores(&info, nanoseconds) }
            .stage("ожидание видеокарты")
            .inspect_err(|error| self.note_loss(error))?;
        self.collect()
    }

    /// Ждёт всю отправленную работу обеих полос.
    pub fn wait_idle(&self, timeout: Duration) -> Result<()> {
        for lane in Lane::ALL {
            let number = *lock(&self.0.lane(lane).last);
            self.wait(Submission { lane, number }, timeout)?;
        }
        Ok(())
    }

    /// Даёт очередь кадра одному потоку: показ окна идёт через неё же.
    pub(crate) fn with_queue<T>(&self, action: impl FnOnce(vk::Queue) -> T) -> T {
        let queue = lock(&self.0.picture.queue);
        action(*queue)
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
        for lane in Lane::ALL {
            let state = self.lane(lane);
            lock(&state.in_flight).clear();
            lock(&state.idle).clear();
        }
        // SAFETY: видеокарта закончила, эти объекты больше никто не читает.
        unsafe {
            for (_, sampler) in lock(&self.samplers).drain() {
                self.device.raw.destroy_sampler(sampler, None);
            }
            for lane in Lane::ALL {
                self.device
                    .raw
                    .destroy_semaphore(self.lane(lane).progress, None);
            }
        }
    }
}
