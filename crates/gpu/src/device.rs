//! Устройство Vulkan и видеопамять. Живёт, пока жива хоть одна текстура.
use crate::{
    clock::{Calibration, Calibrator, TickScale},
    error::{GpuError, GpuFault, Result, Stage},
    journal,
    lane::{Lane, QueuePlaces},
    memory::{BUDGET_EXTENSION, Evictors, Fullness, Ledger, Purpose},
    seat::{Ranking, Ranks},
    transfers::TransferLedger,
    validation::{Complaints, LAYER, Validation},
};
use ash::{ext, khr, vk};
use gpu_allocator::{
    MemoryLocation,
    vulkan::{Allocation, AllocationCreateDesc, AllocationScheme, Allocator, AllocatorCreateDesc},
};
use raw_window_handle::{RawDisplayHandle, RawWindowHandle};
use std::{
    ffi::{CStr, c_char},
    mem::ManuallyDrop,
    sync::{Arc, Mutex, PoisonError},
};

/// Версия Vulkan, где рисование без объектов прохода, новые барьеры и счётчик готовности
/// обязательны, а не дополнительны.
const API_VERSION: u32 = vk::API_VERSION_1_3;

/// Значение включённой настройки слоя проверки.
static ENABLED: vk::Bool32 = vk::TRUE;

/// Без этого программа не рисует вообще.
const REQUIRED: [&CStr; 1] = [khr::push_descriptor::NAME];
/// Без этого нельзя забрать кадр декодера из видеопамяти.
const SHARED_MEMORY: [&CStr; 3] = [
    khr::external_memory_fd::NAME,
    ext::external_memory_dma_buf::NAME,
    ext::image_drm_format_modifier::NAME,
];

/// Система показа сообщает, что закончила с кадром.
const PRESENT_REPORTS: [&CStr; 2] = [khr::present_id::NAME, khr::present_wait::NAME];

/// Куда выводить.
pub(crate) enum SurfaceSource {
    Window {
        display: RawDisplayHandle,
        window: RawWindowHandle,
    },
    /// Вывод без окна и экрана: проверкам видно весь путь показа.
    #[cfg(feature = "readback")]
    Headless,
}

impl SurfaceSource {
    fn extensions(&self) -> Result<Vec<*const c_char>> {
        match self {
            Self::Window { display, .. } => ash_window::enumerate_required_extensions(*display)
                .map(<[_]>::to_vec)
                .stage("расширения окна"),
            #[cfg(feature = "readback")]
            Self::Headless => Ok(vec![
                khr::surface::NAME.as_ptr(),
                ext::headless_surface::NAME.as_ptr(),
            ]),
        }
    }

    fn create(&self, entry: &ash::Entry, instance: &ash::Instance) -> Result<vk::SurfaceKHR> {
        match self {
            // SAFETY: окно живо на время вызова, а владелец вывода держит его и дальше.
            Self::Window { display, window } => unsafe {
                ash_window::create_surface(entry, instance, *display, *window, None)
            },
            #[cfg(feature = "readback")]
            // SAFETY: экземпляр жив, расширение включено при его создании.
            Self::Headless => unsafe {
                ext::headless_surface::Instance::new(entry, instance)
                    .create_headless_surface(&vk::HeadlessSurfaceCreateInfoEXT::default(), None)
            },
        }
        .stage("поверхность окна")
    }
}

/// Для чего память: буферы и текстуры нельзя класть в один кусок вплотную.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Resource {
    Buffer,
    Image,
}

pub(crate) struct SurfaceParts {
    pub(crate) raw: vk::SurfaceKHR,
    pub(crate) functions: khr::surface::Instance,
}

/// Устройство и всё, чему нужно пережить каждую текстуру.
pub(crate) struct Device {
    /// Освобождается вручную раньше устройства, которому принадлежит память.
    allocator: ManuallyDrop<Mutex<Allocator>>,
    pub(crate) raw: ash::Device,
    pub(crate) push_descriptor: khr::push_descriptor::Device,
    /// `None`: видеокарта не умеет принимать кадры декодера.
    pub(crate) shared_memory: Option<khr::external_memory_fd::Device>,
    /// `None`: что стало с кадром после очереди показа, драйвер не скажет.
    pub(crate) present_reports: Option<khr::present_wait::Device>,
    /// `None`: связать часы видеокарты с часами процессора нечем.
    pub(crate) calibrator: Option<Calibrator>,
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) queues: QueuePlaces,
    pub(crate) ranking: Ranking,
    /// Сколько настоящих битов в отметке времени у каждого семейства очередей.
    timestamp_bits: Vec<u32>,
    pub(crate) limits: vk::PhysicalDeviceLimits,
    pub(crate) name: String,
    /// Версия драйвера, как её кодирует производитель.
    pub(crate) driver_version: u32,
    /// Он же словами: «radv, Mesa 26.0.1».
    pub(crate) driver: String,
    /// Какой Vulkan он умеет.
    pub(crate) vulkan: String,
    /// Vulkan считает процессор, настоящей видеокарты за ним нет.
    pub(crate) is_software: bool,
    /// Занятая память по назначению.
    pub(crate) ledger: Ledger,
    /// Кого просить освободить память, когда её не хватает.
    pub(crate) evictors: Evictors,
    pub(crate) fullness: Fullness,
    pub(crate) reports_budget: bool,
    pub(crate) transfers: TransferLedger,
    pub(crate) instance: ash::Instance,
    messenger: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    pub(crate) complaints: Arc<Complaints>,
    /// Загрузчик Vulkan: закрывается последним.
    _entry: ash::Entry,
}

struct Candidate {
    physical: vk::PhysicalDevice,
    queues: QueuePlaces,
    properties: vk::PhysicalDeviceProperties,
    extensions: Vec<&'static CStr>,
    shares_memory: bool,
    reports_presents: bool,
    reports_budget: bool,
    ranks_queues: bool,
    calibration: Option<Calibration>,
    timestamp_bits: Vec<u32>,
}

impl Device {
    pub(crate) fn open(
        validation: Validation,
        window: Option<&SurfaceSource>,
    ) -> Result<(Arc<Self>, Option<SurfaceParts>)> {
        // SAFETY: загружается системная библиотека Vulkan; она живёт в `_entry` до конца.
        let entry = unsafe { ash::Entry::load() }
            .map_err(|error| GpuError::Unavailable(format!("нет библиотеки Vulkan: {error}")))?;
        let complaints = Arc::new(Complaints::default());
        let instance = create_instance(&entry, validation, window, &complaints)?;
        // Дальше любая ошибка обязана закрыть экземпляр: за это отвечает сторож.
        let mut guard = OpenGuard {
            instance: Some(instance.clone()),
            messenger: None,
            surface: None,
        };
        if validation == Validation::Strict {
            let functions = ext::debug_utils::Instance::new(&entry, &instance);
            // SAFETY: приёмник сообщений хранится в `Device` дольше экземпляра.
            let raw = unsafe {
                functions.create_debug_utils_messenger(&complaints.messenger_info(), None)
            }
            .stage("включение проверки Vulkan")?;
            guard.messenger = Some((functions, raw));
        }
        if let Some(source) = window {
            let functions = khr::surface::Instance::new(&entry, &instance);
            let raw = source.create(&entry, &instance)?;
            guard.surface = Some(SurfaceParts { raw, functions });
        }
        let candidate = choose(&entry, &instance, guard.surface.as_ref())?;
        let (raw, ranking) = create_device(&instance, &candidate)?;
        let allocator = Allocator::new(&AllocatorCreateDesc {
            instance: instance.clone(),
            device: raw.clone(),
            physical_device: candidate.physical,
            debug_settings: Default::default(),
            buffer_device_address: false,
            allocation_sizes: Default::default(),
        });
        let allocator = match allocator {
            Ok(allocator) => allocator,
            Err(error) => {
                // SAFETY: у устройства ещё нет ни одного объекта.
                unsafe { raw.destroy_device(None) };
                return Err(GpuError::failed("видеопамять", error));
            }
        };
        let name = candidate
            .properties
            .device_name_as_c_str()
            .map_or_else(|_| "?".into(), |name| name.to_string_lossy().into_owned());
        guard.instance = None;
        let device = Self {
            allocator: ManuallyDrop::new(Mutex::new(allocator)),
            push_descriptor: khr::push_descriptor::Device::new(&instance, &raw),
            shared_memory: candidate
                .shares_memory
                .then(|| khr::external_memory_fd::Device::new(&instance, &raw)),
            present_reports: candidate
                .reports_presents
                .then(|| khr::present_wait::Device::new(&instance, &raw)),
            calibrator: candidate
                .calibration
                .map(|calibration| calibration.open(&instance, &raw)),
            raw,
            physical: candidate.physical,
            queues: candidate.queues,
            ranking,
            timestamp_bits: candidate.timestamp_bits,
            limits: candidate.properties.limits,
            is_software: candidate.properties.device_type == vk::PhysicalDeviceType::CPU,
            name,
            driver_version: candidate.properties.driver_version,
            driver: driver_words(&instance, candidate.physical),
            vulkan: version_words(candidate.properties.api_version),
            ledger: Ledger::default(),
            evictors: Evictors::default(),
            fullness: Fullness::default(),
            reports_budget: candidate.reports_budget,
            transfers: TransferLedger::default(),
            instance,
            messenger: guard.messenger.take(),
            complaints,
            _entry: entry,
        };
        Ok((Arc::new(device), guard.surface.take()))
    }

    /// Берёт кусок видеопамяти из общего запаса.
    pub(crate) fn allocate(
        &self,
        purpose: Purpose,
        requirements: vk::MemoryRequirements,
        location: MemoryLocation,
        resource: Resource,
    ) -> Result<Allocation> {
        let attempt = || {
            self.allocator
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .allocate(&AllocationCreateDesc {
                    name: purpose.label(),
                    requirements,
                    location,
                    linear: resource == Resource::Buffer,
                    allocation_scheme: AllocationScheme::GpuAllocatorManaged,
                })
        };
        let allocation = attempt()
            .or_else(|error| {
                // Запасы, которыми сейчас никто не пользуется, уступают место живой работе.
                let released = self.evictors.release(requirements.size);
                journal::evicted(requirements.size, released);
                if released == 0 {
                    return Err(error);
                }
                attempt()
            })
            .map_err(|error| {
                journal::exhausted(Some(purpose), requirements.size, self.ledger.total());
                GpuError::OutOfMemory(format!("{}: {error}", purpose.label()))
            })?;
        self.ledger.add(purpose, allocation.size());
        self.note_fullness();
        Ok(allocation)
    }

    /// Драйвер бывает отказывает по размеру ещё до выделения: для человека это та же нехватка памяти.
    pub(crate) fn note_shortage(&self, error: &GpuError, purpose: Purpose, wanted: u64) {
        if error.fault() == GpuFault::OutOfMemory {
            journal::exhausted(Some(purpose), wanted, self.ledger.total());
        }
    }

    /// Сколько байт распределитель уже взял у системы, но никому не отдал.
    pub(crate) fn spare_bytes(&self) -> u64 {
        let allocator = self
            .allocator
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let report = allocator.generate_report();
        let taken = report.total_capacity_bytes;
        taken.saturating_sub(report.total_allocated_bytes)
    }

    pub(crate) fn free(&self, purpose: Purpose, allocation: Allocation) {
        self.ledger.remove(purpose, allocation.size());
        let freed = self
            .allocator
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .free(allocation);
        // Возможно только при порче учёта памяти; вызывают нас из `Drop`, вернуть ошибку некуда.
        if let Err(error) = freed {
            eprintln!("Видеопамять не освобождена: {error}");
        }
    }

    /// Как читать отметки времени полосы. `None`: её очередь их не ставит.
    pub(crate) fn tick_scale(&self, lane: Lane) -> Option<TickScale> {
        let family = self.queues.of(lane).family as usize;
        let bits = self.timestamp_bits.get(family).copied()?;
        TickScale::new(self.limits.timestamp_period, bits)
    }

    /// Чему кратно начало места внутри буфера.
    pub(crate) fn part_step(&self) -> u64 {
        // Копирование и заливка работают четвёрками байтов, даже если шейдеру хватило бы меньшего.
        self.limits.min_storage_buffer_offset_alignment.max(4)
    }

    /// Номер подходящего вида памяти среди разрешённых маской `allowed`.
    pub(crate) fn memory_type(&self, allowed: u32) -> Option<u32> {
        // SAFETY: видеокарта принадлежит живому экземпляру.
        let properties = unsafe {
            self.instance
                .get_physical_device_memory_properties(self.physical)
        };
        (0..properties.memory_type_count).find(|index| allowed & (1 << index) != 0)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: это последний владелец устройства: текстуры и буферы держат `Arc<Device>`,
        // а очередь перед уходом дождалась видеокарту. Память освобождается ровно один раз.
        unsafe {
            ManuallyDrop::drop(&mut self.allocator);
            self.raw.destroy_device(None);
            if let Some((functions, messenger)) = self.messenger.take() {
                functions.destroy_debug_utils_messenger(messenger, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}

/// Закрывает начатое, если устройство открыть не удалось.
struct OpenGuard {
    instance: Option<ash::Instance>,
    messenger: Option<(ext::debug_utils::Instance, vk::DebugUtilsMessengerEXT)>,
    surface: Option<SurfaceParts>,
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        let Some(instance) = self.instance.take() else {
            return;
        };
        // SAFETY: объекты созданы этим экземпляром и никому не переданы.
        unsafe {
            if let Some(surface) = self.surface.take() {
                surface.functions.destroy_surface(surface.raw, None);
            }
            if let Some((functions, messenger)) = self.messenger.take() {
                functions.destroy_debug_utils_messenger(messenger, None);
            }
            instance.destroy_instance(None);
        }
    }
}

fn create_instance(
    entry: &ash::Entry,
    validation: Validation,
    window: Option<&SurfaceSource>,
    complaints: &Arc<Complaints>,
) -> Result<ash::Instance> {
    let application = vk::ApplicationInfo::default()
        .application_name(c"Fasticreator")
        .api_version(API_VERSION);
    let mut extensions: Vec<*const c_char> = Vec::new();
    if let Some(source) = window {
        extensions.extend(source.extensions()?);
    }
    let layers = [LAYER.as_ptr()];
    // Кроме самих вызовов проверяем порядок доступа к памяти: это главный источник зависаний.
    let mut check_order = vk::LayerSettingEXT::default()
        .layer_name(LAYER)
        .setting_name(c"validate_sync")
        .ty(vk::LayerSettingTypeEXT::BOOL32);
    // Привязка принимает байты и считает их, а Vulkan ждёт одно выровненное значение.
    check_order.value_count = 1;
    check_order.p_values = (&raw const ENABLED).cast();
    let settings = [check_order];
    let mut layer_settings = vk::LayerSettingsCreateInfoEXT::default().settings(&settings);
    let mut messenger = complaints.messenger_info();
    let mut info = vk::InstanceCreateInfo::default().application_info(&application);
    if validation == Validation::Strict {
        extensions.push(ext::debug_utils::NAME.as_ptr());
        extensions.push(ext::layer_settings::NAME.as_ptr());
        info = info
            .enabled_layer_names(&layers)
            .push_next(&mut layer_settings)
            .push_next(&mut messenger);
    }
    let info = info.enabled_extension_names(&extensions);
    // SAFETY: все указатели в описании живы до конца вызова.
    unsafe { entry.create_instance(&info, None) }.map_err(|code| {
        GpuError::Unavailable(match code {
            vk::Result::ERROR_LAYER_NOT_PRESENT => {
                "не установлен слой проверки vulkan-validation-layers".into()
            }
            other => format!("Vulkan не запустился: {other}"),
        })
    })
}

/// Выбирает видеокарту. Экономная встроенная идёт первой: окно и помощник экспорта обязаны
/// выбрать одну и ту же, а декодер работает на ней же.
fn choose(
    entry: &ash::Entry,
    instance: &ash::Instance,
    surface: Option<&SurfaceParts>,
) -> Result<Candidate> {
    // SAFETY: экземпляр жив.
    let devices = unsafe { instance.enumerate_physical_devices() }.stage("список видеокарт")?;
    let mut refusals = Vec::new();
    let mut suitable = Vec::new();
    for physical in devices {
        match examine(entry, instance, surface, physical) {
            Ok(candidate) => suitable.push(candidate),
            Err(reason) => refusals.push(reason),
        }
    }
    suitable
        .into_iter()
        .min_by_key(|candidate| match candidate.properties.device_type {
            vk::PhysicalDeviceType::INTEGRATED_GPU => 0,
            vk::PhysicalDeviceType::DISCRETE_GPU => 1,
            vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
            _ => 3,
        })
        .ok_or_else(|| {
            GpuError::Unavailable(if refusals.is_empty() {
                "драйвер Vulkan не нашёл ни одной".into()
            } else {
                refusals.join("; ")
            })
        })
}

/// Название драйвера и его версия, как их пишет он сам.
fn driver_words(instance: &ash::Instance, physical: vk::PhysicalDevice) -> String {
    let mut driver = vk::PhysicalDeviceDriverProperties::default();
    let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut driver);
    // SAFETY: видеокарта получена от этого же экземпляра, а Vulkan 1.3 знает обе записи.
    unsafe { instance.get_physical_device_properties2(physical, &mut properties) };
    let name = driver.driver_name_as_c_str().unwrap_or(c"?");
    let version = driver.driver_info_as_c_str().unwrap_or(c"");
    let words = [name, version].map(|part| part.to_string_lossy().into_owned());
    let words = words.into_iter().filter(|part| !part.is_empty());
    words.collect::<Vec<_>>().join(", ")
}

fn version_words(version: u32) -> String {
    let parts = [
        vk::api_version_major(version),
        vk::api_version_minor(version),
        vk::api_version_patch(version),
    ];
    parts.map(|part| part.to_string()).join(".")
}

/// Подходит ли видеокарта; в ошибке — чего не хватает.
fn examine(
    entry: &ash::Entry,
    instance: &ash::Instance,
    surface: Option<&SurfaceParts>,
    physical: vk::PhysicalDevice,
) -> std::result::Result<Candidate, String> {
    // SAFETY: видеокарта получена от этого же экземпляра.
    let properties = unsafe { instance.get_physical_device_properties(physical) };
    let name = properties
        .device_name_as_c_str()
        .unwrap_or(c"?")
        .to_string_lossy()
        .into_owned();
    if properties.api_version < API_VERSION {
        return Err(format!("{name}: нужен Vulkan 1.3"));
    }
    // SAFETY: то же.
    let available = unsafe { instance.enumerate_device_extension_properties(physical) }
        .map_err(|code| format!("{name}: {code}"))?;
    let has = |wanted: &CStr| {
        available
            .iter()
            .any(|extension| extension.extension_name_as_c_str() == Ok(wanted))
    };
    let mut extensions = REQUIRED.to_vec();
    if surface.is_some() {
        extensions.push(khr::swapchain::NAME);
    }
    if let Some(missing) = extensions.iter().find(|wanted| !has(wanted)) {
        return Err(format!("{name}: нет {}", missing.to_string_lossy()));
    }
    let shares_memory = SHARED_MEMORY.iter().all(|wanted| has(wanted));
    if shares_memory {
        extensions.extend(SHARED_MEMORY);
    }
    let reports_budget = has(BUDGET_EXTENSION);
    if reports_budget {
        extensions.push(BUDGET_EXTENSION);
    }
    let ranks_queues = has(khr::global_priority::NAME);
    if ranks_queues {
        extensions.push(khr::global_priority::NAME);
    }
    let reports_presents = surface.is_some()
        && PRESENT_REPORTS.iter().all(|wanted| has(wanted))
        && reports_presents(instance, physical);
    if reports_presents {
        extensions.extend(PRESENT_REPORTS);
    }
    let calibration = Calibration::offered(entry, instance, physical, has);
    extensions.extend(calibration.map(Calibration::name));
    // SAFETY: то же.
    let families = unsafe { instance.get_physical_device_queue_family_properties(physical) };
    let family = (0u32..)
        .zip(&families)
        .find(|(index, family)| {
            let draws = family
                .queue_flags
                .contains(vk::QueueFlags::GRAPHICS | vk::QueueFlags::COMPUTE);
            let shows = surface.is_none_or(|surface| {
                // SAFETY: поверхность и видеокарта одного экземпляра.
                unsafe {
                    surface.functions.get_physical_device_surface_support(
                        physical,
                        *index,
                        surface.raw,
                    )
                }
                .unwrap_or(false)
            });
            draws && shows
        })
        .map(|(index, _)| index)
        .ok_or_else(|| format!("{name}: не умеет рисовать в это окно"))?;
    Ok(Candidate {
        physical,
        queues: QueuePlaces::choose(&families, family),
        properties,
        extensions,
        shares_memory,
        reports_presents,
        reports_budget,
        ranks_queues,
        calibration,
        timestamp_bits: families
            .iter()
            .map(|family| family.timestamp_valid_bits)
            .collect(),
    })
}

/// Расширение бывает, а сама возможность выключена: её спрашивают отдельно.
fn reports_presents(instance: &ash::Instance, physical: vk::PhysicalDevice) -> bool {
    let mut numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default();
    let mut waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default();
    let mut features = vk::PhysicalDeviceFeatures2::default()
        .push_next(&mut numbers)
        .push_next(&mut waits);
    // SAFETY: видеокарта получена от этого экземпляра, оба расширения у неё есть.
    unsafe { instance.get_physical_device_features2(physical, &mut features) };
    numbers.present_id == vk::TRUE && waits.present_wait == vk::TRUE
}

/// Открывает видеокарту с лучшим старшинством очередей, какое разрешит система.
fn create_device(
    instance: &ash::Instance,
    candidate: &Candidate,
) -> Result<(ash::Device, Ranking)> {
    const STAGE: &str = "открытие видеокарты";
    if !candidate.ranks_queues {
        let device = open_with_queues(instance, candidate, None).stage(STAGE)?;
        return Ok((device, Ranking::Unsupported));
    }
    let mut refusal = vk::Result::ERROR_NOT_PERMITTED_KHR;
    for ranks in Ranks::wanted(&candidate.queues) {
        match open_with_queues(instance, candidate, Some(ranks)) {
            Ok(device) => return Ok((device, Ranking::Granted(ranks))),
            // Система вправе не дать менять старшинство очередей: тогда просим меньше.
            Err(
                code @ (vk::Result::ERROR_NOT_PERMITTED_KHR
                | vk::Result::ERROR_INITIALIZATION_FAILED),
            ) => refusal = code,
            Err(code) => return Err(code).stage(STAGE),
        }
    }
    Err(refusal).stage(STAGE)
}

/// `ranks` — старшинство, о котором просят систему; `None` — драйвер о нём не знает.
fn open_with_queues(
    instance: &ash::Instance,
    candidate: &Candidate,
    ranks: Option<Ranks>,
) -> std::result::Result<ash::Device, vk::Result> {
    let requests = candidate.queues.requests();
    let mut wanted: Vec<_> = requests
        .iter()
        .map(|request| {
            let rank = ranks?
                .of_family(&candidate.queues, request.family)
                .vulkan()?;
            Some(vk::DeviceQueueGlobalPriorityCreateInfoKHR::default().global_priority(rank))
        })
        .collect();
    let queues: Vec<_> = requests
        .iter()
        .zip(&mut wanted)
        .map(|(request, rank)| {
            let queue = vk::DeviceQueueCreateInfo::default()
                .queue_family_index(request.family)
                .queue_priorities(&request.priorities);
            match rank {
                Some(rank) => queue.push_next(rank),
                None => queue,
            }
        })
        .collect();
    let extensions: Vec<*const c_char> = candidate
        .extensions
        .iter()
        .map(|name| name.as_ptr())
        .collect();
    let mut vulkan12 = vk::PhysicalDeviceVulkan12Features::default().timeline_semaphore(true);
    let mut vulkan13 = vk::PhysicalDeviceVulkan13Features::default()
        .dynamic_rendering(true)
        .synchronization2(true);
    let mut numbers = vk::PhysicalDevicePresentIdFeaturesKHR::default().present_id(true);
    let mut waits = vk::PhysicalDevicePresentWaitFeaturesKHR::default().present_wait(true);
    let mut info = vk::DeviceCreateInfo::default()
        .queue_create_infos(&queues)
        .enabled_extension_names(&extensions)
        .push_next(&mut vulkan12)
        .push_next(&mut vulkan13);
    if candidate.reports_presents {
        info = info.push_next(&mut numbers).push_next(&mut waits);
    }
    // SAFETY: расширения и возможности проверены в `examine`, остальное обязательно для Vulkan 1.3.
    unsafe { instance.create_device(candidate.physical, &info, None) }
}
