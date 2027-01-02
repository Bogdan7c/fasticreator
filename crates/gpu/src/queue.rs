//! [`Gpu`]: единственный путь к видеокарте. Отправляет записи и помнит, что ещё не готово.
use crate::{
    buffer::Buffer,
    clock::CardClock,
    device::{Device, SurfaceParts, SurfaceSource},
    error::{GpuError, Result, Stage},
    feed::{BuiltInFeed, Profiler},
    journal::{self, Flight},
    lane::{Lane, LaneProgress, LaneState, QueuePlace, SharedQueue},
    memory::Purpose,
    pipeline::{Pipeline, PipelineSpec},
    recorder::Recorder,
    stopwatch::{MarkShelf, Stopwatch},
    tape::{Commands, Tape},
    texture::{Format, Region, Sampler, Size, Texture},
    transfers::{Transfer, TransferReason},
    validation::Validation,
};
use ash::vk;
use std::{
    any::Any,
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use trace::FrameTrace;

mod purpose;

/// Отправленная работа: по ней можно дождаться конца.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Submission {
    pub(crate) lane: Lane,
    /// Номера растут отдельно в каждой полосе.
    pub(crate) number: u64,
}

impl Submission {
    pub fn lane(self) -> Lane {
        self.lane
    }

    /// Порядковый номер отправки в её полосе, считая с единицы.
    pub fn number(self) -> u64 {
        self.number
    }
}

/// Чем кончилось ожидание к сроку. Опоздание — не поломка: что делать дальше, решает тот, кто ждал.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    /// Срок вышел, а видеокарта ещё работает.
    Late,
}

/// Копия дешёвая: устройство и очереди одни на всех. Работать можно из любого потока.
#[derive(Clone)]
pub struct Gpu {
    inner: Arc<Inner>,
    /// Ради чего работают через эту копию. Устройство об этом не знает: у соседней копии цель другая.
    purpose: FrameTrace,
}

struct Inner {
    /// Опустошаются раньше остальных полей: в них лежат ресурсы незаконченной работы.
    picture: LaneState,
    background: LaneState,
    sound: LaneState,
    samplers: Mutex<HashMap<Sampler, vk::Sampler>>,
    lost: Mutex<Option<String>>,
    profiler: Arc<Profiler>,
    built_in_feed: BuiltInFeed,
    /// Свободные наборы отметок времени.
    marks: MarkShelf,
    clock: CardClock,
    /// Номер этой видеокарты среди открытых программой: у каждой свой счёт отправок.
    number: u64,
    device: Arc<Device>,
}

impl Inner {
    fn lane(&self, lane: Lane) -> &LaneState {
        match lane {
            Lane::Picture => &self.picture,
            Lane::Background => &self.background,
            Lane::Sound => &self.sound,
        }
    }
}

pub(crate) struct InFlight {
    submission: Submission,
    /// Когда процессор отдал запись.
    sent: Instant,
    /// Она же для журнала.
    flight: Flight,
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
    /// Места, которые процессор трогает сам: до конца записи они заняты.
    pub(crate) exchanged: Vec<Buffer>,
    /// Что запись перевозит. Брошенная ничего не перевезла, поэтому считается только отправленное.
    pub(crate) transfers: Vec<Transfer>,
}

/// Сигналы между показом окна и отправкой.
#[derive(Clone, Copy)]
pub(crate) struct WindowSignals {
    /// Система показа освободила картинку окна.
    pub(crate) acquired: vk::Semaphore,
    /// Кадр дорисован, его можно показывать.
    pub(crate) rendered: vk::Semaphore,
}

const WAITING: &str = "ожидание видеокарты";
/// Сколько отправок полосы бывает в пути, пока драйвер принимает новую не задумываясь. Очередь драйвера конечна: у amdgpu
/// это 32 работы, а следующая отправка молча ждёт внутри вызова, пока не кончится самая старая, хоть целую секунду.
/// Это свойство драйвера, а не выбор человека. Запас оставлен на отправки соседей по полосе.
const MOST_IN_FLIGHT: u64 = 24;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под замками только списки и номера: паника соседа их не портит.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Gpu {
    /// Одно ли это открытое устройство. Потерянную карту открывают заново, и всё, что лежало на прежней, новой не принадлежит.
    pub fn is_same_device(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// Открывает видеокарту без окна: для экспорта и проверок.
    pub fn headless(validation: Validation) -> Result<Self> {
        Self::open(validation, None).map(|(gpu, _)| gpu)
    }

    pub(crate) fn open(
        validation: Validation,
        window: Option<&SurfaceSource>,
    ) -> Result<(Self, Option<SurfaceParts>)> {
        let (device, surface) = Device::open(validation, window)?;
        let places = device.queues;
        let mut opened: Vec<(QueuePlace, SharedQueue)> = Vec::new();
        // Полосы с одной очередью получают и один замок на неё.
        let mut open_lane = |lane| {
            let place = places.of(lane);
            let known = opened.iter().find(|(known, _)| *known == place);
            let queue = known.map(|(_, queue)| queue.clone()).unwrap_or_else(|| {
                // SAFETY: очередь запрошена при открытии устройства.
                let raw = unsafe { device.raw.get_device_queue(place.family, place.index) };
                let queue = Arc::new(Mutex::new(raw));
                opened.push((place, queue.clone()));
                queue
            });
            LaneState::open(&device, queue)
        };
        static OPENED: AtomicU64 = AtomicU64::new(0);
        let inner = Inner {
            picture: open_lane(Lane::Picture)?,
            background: open_lane(Lane::Background)?,
            sound: open_lane(Lane::Sound)?,
            samplers: Mutex::default(),
            lost: Mutex::new(None),
            profiler: Arc::default(),
            built_in_feed: BuiltInFeed::default(),
            marks: MarkShelf::default(),
            clock: CardClock::default(),
            number: OPENED.fetch_add(1, Ordering::Relaxed),
            device,
        };
        let gpu = Self {
            inner: Arc::new(inner),
            purpose: FrameTrace::UNKNOWN,
        };
        Ok((gpu, surface))
    }

    pub(crate) fn device(&self) -> &Arc<Device> {
        &self.inner.device
    }

    pub(crate) fn profiler(&self) -> &Arc<Profiler> {
        &self.inner.profiler
    }

    pub(crate) fn built_in_feed(&self) -> &BuiltInFeed {
        &self.inner.built_in_feed
    }

    pub(crate) fn mark_shelf(&self) -> &MarkShelf {
        &self.inner.marks
    }

    /// Говорит ли драйвер, что стало с кадром после очереди показа. Нет — показанным не доказать ни один.
    pub fn reports_presents(&self) -> bool {
        self.inner.device.present_reports.is_some()
    }

    /// Название видеокарты.
    pub fn name(&self) -> &str {
        &self.inner.device.name
    }

    /// Название видеокарты вместе с версией драйвера: сменилось хоть одно — и проверенный
    /// шейдер может повести себя иначе.
    pub fn card(&self) -> String {
        let device = &self.inner.device;
        format!("{} driver {:x}", device.name, device.driver_version)
    }

    /// Драйвер и Vulkan словами: для отчёта, который читает человек.
    pub fn driver(&self) -> String {
        let device = &self.inner.device;
        format!("{}, Vulkan {}", device.driver, device.vulkan)
    }

    /// Рисует процессор, а не видеокарта: зависание здесь никому не мешает.
    pub fn is_software(&self) -> bool {
        self.inner.device.is_software
    }

    /// Наибольшая сторона текстуры.
    pub fn max_texture_side(&self) -> u32 {
        self.inner.device.limits.max_image_dimension2_d
    }

    /// Чему кратно начало места внутри буфера: см. [`Buffer::part`].
    pub fn part_step(&self) -> u64 {
        self.inner.device.part_step()
    }

    /// Причина, по которой видеокарта потеряна. После этого рисовать ею нельзя.
    pub fn lost(&self) -> Option<String> {
        lock(&self.inner.lost).clone()
    }

    /// Нарушения, найденные строгой проверкой. Без неё список пуст.
    pub fn complaints(&self) -> Vec<String> {
        self.inner.device.complaints.list()
    }

    /// Новая текстура. Содержимого в ней нет: первый проход обязан начаться с очистки.
    pub fn create_texture(&self, purpose: Purpose, size: Size, format: Format) -> Result<Texture> {
        Texture::create(&self.inner.device, purpose, size, format)
    }

    pub fn create_pipeline(&self, spec: &PipelineSpec<'_>) -> Result<Pipeline> {
        self.while_building(spec.label, || Pipeline::create(&self.inner.device, spec))
    }

    /// Буфер с вершинами или индексами; `parts` складываются подряд.
    pub fn create_geometry(&self, parts: &[&[u8]]) -> Result<Buffer> {
        Buffer::filled(&self.inner.device, TransferReason::Geometry, parts)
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
        let reused = lock(&self.inner.lane(lane).idle).pop();
        let commands = match reused {
            Some(commands) => commands,
            None => Commands::create(&self.inner.device, lane)?,
        };
        Tape::begin(self.clone(), commands)
    }

    pub(crate) fn sampler(&self, sampler: Sampler) -> Result<vk::Sampler> {
        let mut samplers = lock(&self.inner.samplers);
        if let Some(raw) = samplers.get(&sampler) {
            return Ok(*raw);
        }
        let raw = sampler.create(&self.inner.device.raw)?;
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
            exchanged,
            transfers,
        } = departure;
        let lane = commands.lane;
        let state = self.inner.lane(lane);
        let began = journal::began(&journal::SUBMIT);
        let buffers = [vk::CommandBufferSubmitInfo::default().command_buffer(commands.buffer)];
        let mut waits: Vec<_> = after
            .iter()
            .map(|earlier| self.inner.lane(earlier.lane).wait_info(*earlier))
            .collect();
        waits.extend(window.iter().map(|signals| {
            vk::SemaphoreSubmitInfo::default()
                .semaphore(signals.acquired)
                .stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
        }));
        let submission = {
            let mut last = lock(&state.last);
            let ahead = self.ahead_of(lane, &after);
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
            let uses = || {
                let places = exchanged.iter();
                places.filter_map(|buffer| Some((buffer.card_uses()?, buffer.place())))
            };
            for (uses, place) in uses() {
                uses.lock().occupy(place, submission);
            }
            let queue = lock(&state.queue);
            let sent = Instant::now();
            // SAFETY: очередь под замком; запись закончена, её ресурсы сохраняются ниже.
            let accepted = unsafe {
                self.inner
                    .device
                    .raw
                    .queue_submit2(*queue, &info, vk::Fence::null())
            }
            .stage("отправка работы");
            // Часы спрашивают, только если отправку пишут.
            let accepted_at = began.map_or(sent, |_| Instant::now());
            drop(queue);
            if let Err(error) = accepted {
                journal::refused(self.purpose, &error, Some(lane));
                self.note_loss(&error);
                for (uses, _) in uses() {
                    uses.lock().forget(submission);
                }
                return Err(error);
            }
            for (uses, _) in uses() {
                uses.lock().settle(submission);
            }
            *last = submission.number;
            state.sent.store(submission.number, Ordering::Relaxed);
            if stopwatch.as_ref().is_some_and(Stopwatch::tells_journal) {
                state.measured.store(submission.number, Ordering::Relaxed);
            }
            let flight = Flight {
                id: self.numbered(submission),
                lane,
                accepted: accepted_at,
                ahead,
            };
            // Под замком номера: список обязан идти по порядку.
            let mut in_flight = lock(&state.in_flight);
            in_flight.push_back(InFlight {
                submission,
                sent,
                flight,
                commands,
                stopwatch,
                resources,
            });
            if let Some(began) = began {
                journal::submitted(&flight, self.purpose, began, in_flight.len());
            }
            journal::copied(flight.id, &transfers);
            submission
        };
        for transfer in transfers {
            self.inner.device.transfers.add(transfer);
        }
        self.tidy_after(lane);
        Ok(submission)
    }

    /// Освобождает ресурсы законченной работы, никого не дожидаясь: полосу, которую уже убирает соседний поток,
    /// пропускает. Неудача уборки не повод отвечать отказом: потерю видеокарты запомнит [`Self::note_loss`].
    /// Звука не касается: за ним убирает [`Self::tidy_sound`].
    pub fn tidy(&self) {
        self.tidy_after(Lane::Picture);
    }

    /// То же для одной полосы звука: чужих ресурсов здесь не освобождает. Пока звук идёт, за ним убирает следующая
    /// отправка. На паузе и после остановки её не будет, и без этого вызова последний блок не отдал бы ни памяти,
    /// ни замеров.
    pub fn tidy_sound(&self) {
        self.tidy_after(Lane::Sound);
    }

    fn tidy_after(&self, lane: Lane) {
        for lane in lane.neighbours() {
            let state = self.inner.lane(*lane);
            // Полосу уже убирает другой поток: ждать его здесь незачем.
            let Ok(releasing) = state.releasing.try_lock() else {
                continue;
            };
            if let Err(error) = self.collect_lane(*lane, &releasing) {
                eprintln!("Законченная работа видеокарты убрана с ошибкой: {error}");
            }
        }
    }

    /// Освобождает ресурсы законченной работы кадра и фоновой полосы. Видеокарту не ждёт, а соседний поток,
    /// который уже занят тем же, дожидается: после ответа ресурсы точно уничтожены. Звука не касается, как и
    /// [`Self::tidy`].
    pub fn collect(&self) -> Result<()> {
        self.collect_after(Lane::Picture)
    }

    fn collect_after(&self, lane: Lane) -> Result<()> {
        for lane in lane.neighbours() {
            self.collect_lane(*lane, &lock(&self.inner.lane(*lane).releasing))?;
        }
        Ok(())
    }

    fn collect_lane(&self, lane: Lane, _releasing: &MutexGuard<'_, ()>) -> Result<()> {
        let state = self.inner.lane(lane);
        let done = self.done(lane)?;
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
        let mut outcome = Ok(());
        // Ресурсы уходят уже без замка списка: среди них бывают кадры чужих библиотек.
        for work in finished {
            let InFlight {
                submission,
                sent,
                flight,
                commands,
                stopwatch,
                resources,
            } = work;
            drop(resources);
            // Неудача с одной записью не мешает убрать остальные.
            match stopwatch {
                Some(stopwatch) => {
                    let told = self.while_reading_marks(lane, || {
                        let (marks, clock) = (&self.inner.marks, &self.inner.clock);
                        stopwatch.report(submission, sent, &flight, marks, clock)
                    });
                    outcome = outcome.and(told);
                }
                None => journal::noticed_finished(flight.id),
            }
            match commands.reset() {
                Ok(()) => lock(&state.idle).push(commands),
                Err(error) => outcome = outcome.and(Err(error)),
            }
        }
        outcome
    }

    /// До какой отправки видеокарта дошла в этой полосе.
    pub(crate) fn done(&self, lane: Lane) -> Result<u64> {
        self.inner
            .lane(lane)
            .done(&self.inner.device)
            .inspect_err(|error| self.note_loss(error))
    }

    /// Закончила ли видеокарта эту работу. Не ждёт и ничего не освобождает.
    pub fn is_finished(&self, submission: Submission) -> Result<bool> {
        Ok(submission.number <= self.done(submission.lane)?)
    }

    /// Сколько работ отдано полосе и сколько из них закончено. Не ждёт.
    pub fn progress(&self, lane: Lane) -> Result<LaneProgress> {
        // Сначала законченное: иначе работа, отправленная между вопросами, вышла бы законченной раньше отправки.
        let finished = self.done(lane)?;
        let sent = *lock(&self.inner.lane(lane).last);
        Ok(LaneProgress { sent, finished })
    }

    /// Та же ли это видеокарта. Буферы одной другая не поймёт, и в общую запись они не ложатся.
    pub fn is_same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// Примет ли полоса ещё одну работу сразу. Кому нельзя опаздывать, спрашивает об этом перед отправкой: иначе она
    /// сама простояла бы неизвестно сколько, и никакой срок ожидания этого не ограничил бы.
    pub fn has_room(&self, lane: Lane) -> Result<bool> {
        self.in_the_way(lane)
            .map_or(Ok(true), |oldest| self.is_finished(oldest))
    }

    /// Ждёт, пока полоса сможет принять работу сразу, но не дольше `timeout`.
    pub fn wait_for_room(&self, lane: Lane, timeout: Duration) -> Result<Readiness> {
        self.in_the_way(lane)
            .map_or(Ok(Readiness::Ready), |oldest| {
                self.wait_for(oldest, timeout)
            })
    }

    /// Отправка, которая должна закончиться, чтобы в полосе нашлось место. `None` — место есть и так.
    fn in_the_way(&self, lane: Lane) -> Option<Submission> {
        let last = *lock(&self.inner.lane(lane).last);
        let number = (last + 1).checked_sub(MOST_IN_FLIGHT)?;
        (number > 0).then_some(Submission { lane, number })
    }

    /// Ждёт конца работы не дольше `timeout` и ничего не освобождает: вызывающий тратит только своё время. Замеры
    /// этой работы подписчики получат вместе с уборкой: [`Self::tidy`], [`Self::tidy_sound`] или следующая отправка.
    pub fn wait_for(&self, submission: Submission, timeout: Duration) -> Result<Readiness> {
        let semaphores = [self.inner.lane(submission.lane).progress];
        let values = [submission.number];
        let info = vk::SemaphoreWaitInfo::default()
            .semaphores(&semaphores)
            .values(&values);
        let nanoseconds = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // Готового не ждут: такой вопрос в журнале был бы только шумом.
        let began =
            journal::began(&journal::WAIT).filter(|_| self.is_finished(submission) == Ok(false));
        // SAFETY: счётчик живёт вместе с полосой.
        let answer = match unsafe { self.inner.device.raw.wait_semaphores(&info, nanoseconds) } {
            Ok(()) => Ok(Readiness::Ready),
            Err(vk::Result::TIMEOUT) => Ok(Readiness::Late),
            Err(code) => Err(code)
                .stage(WAITING)
                .inspect_err(|error| self.note_loss(error)),
        };
        if let Some(began) = began {
            journal::waited(self, submission, began, &answer);
        }
        answer
    }

    /// Ждёт конца работы и освобождает её ресурсы, а с ними законченное в соседней полосе. Опоздание — ошибка.
    pub fn wait(&self, submission: Submission, timeout: Duration) -> Result<()> {
        match self.wait_for(submission, timeout)? {
            Readiness::Ready => self.collect_after(submission.lane),
            Readiness::Late => Err(GpuError::Timeout { stage: WAITING }),
        }
    }

    /// Ждёт всю отправленную работу всех полос.
    pub fn wait_idle(&self, timeout: Duration) -> Result<()> {
        for lane in Lane::ALL {
            let number = *lock(&self.inner.lane(lane).last);
            self.wait(Submission { lane, number }, timeout)?;
        }
        Ok(())
    }

    /// Даёт очередь кадра одному потоку: показ окна идёт через неё же.
    pub(crate) fn with_queue<T>(&self, action: impl FnOnce(vk::Queue) -> T) -> T {
        let queue = lock(&self.inner.picture.queue);
        action(*queue)
    }

    pub(crate) fn note_loss(&self, error: &GpuError) {
        if let GpuError::Lost(reason) = error {
            let mut lost = lock(&self.inner.lost);
            // Дальше об этом говорит каждый вызов, а пропала видеокарта один раз.
            if lost.is_none() {
                *lost = Some(reason.clone());
                journal::lost(self.purpose);
            }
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
        self.marks.clear();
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
