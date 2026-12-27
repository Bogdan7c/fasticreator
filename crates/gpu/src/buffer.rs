//! Буферы: от процессора к видеокарте, обратно и целиком в видеопамяти.
use crate::{
    device::{Device, Resource},
    error::{GpuError, Result, Stage},
    host::CardUses,
    memory::Purpose,
    transfers::{Transfer, TransferDirection, TransferReason},
};
use ash::vk;
use gpu_allocator::{MemoryLocation, vulkan::Allocation};
use std::{ops::Range, ptr::NonNull, sync::Arc};

/// Память видеокарты или место внутри неё. Копия дешёвая: память одна на всех.
#[derive(Clone)]
pub struct Buffer {
    memory: Arc<Inner>,
    /// Откуда начинается это место, в байтах от начала памяти.
    offset: u64,
    size: u64,
}

/// Равны только копии одного и того же места, а не буферы с одинаковым содержимым.
impl PartialEq for Buffer {
    fn eq(&self, other: &Self) -> bool {
        self.raw() == other.raw() && self.place() == other.place()
    }
}

impl Eq for Buffer {}

/// Кто обращается к памяти мимо команд видеокарты.
enum HostSide {
    /// Никто: процессор пишет её один раз при создании или не видит вовсе.
    None,
    /// Процессор пишет, шейдер читает.
    Writes(CardUses),
    /// Шейдер пишет, процессор читает.
    Reads(CardUses),
}

struct Inner {
    raw: vk::Buffer,
    /// `None` только внутри `Drop`.
    allocation: Option<Allocation>,
    size: u64,
    purpose: Purpose,
    host: HostSide,
    device: Arc<Device>,
}

/// Чем занимается память, которую шейдер видит сам.
const STORAGE: vk::BufferUsageFlags = vk::BufferUsageFlags::from_raw(
    vk::BufferUsageFlags::STORAGE_BUFFER.as_raw()
        | vk::BufferUsageFlags::TRANSFER_SRC.as_raw()
        | vk::BufferUsageFlags::TRANSFER_DST.as_raw(),
);

impl Buffer {
    fn whole(memory: Inner) -> Self {
        Self {
            offset: 0,
            size: memory.size,
            memory: Arc::new(memory),
        }
    }

    /// Буфер с готовым содержимым: вершины, индексы, параметры или пиксели.
    /// `parts` складываются подряд; `reason` — ради чего процессор их пишет.
    pub(crate) fn filled(
        device: &Arc<Device>,
        reason: TransferReason,
        parts: &[&[u8]],
    ) -> Result<Self> {
        let size = parts.iter().map(|part| part.len()).sum::<usize>();
        let usage = vk::BufferUsageFlags::TRANSFER_SRC
            | vk::BufferUsageFlags::VERTEX_BUFFER
            | vk::BufferUsageFlags::INDEX_BUFFER
            | vk::BufferUsageFlags::STORAGE_BUFFER;
        let mut inner = Inner::create(
            device,
            Purpose::Transfer,
            size as u64,
            usage,
            MemoryLocation::CpuToGpu,
            HostSide::None,
        )?;
        let memory = inner
            .allocation
            .as_mut()
            .and_then(Allocation::mapped_slice_mut)
            .ok_or_else(|| GpuError::failed("буфер", "память недоступна процессору"))?;
        let mut offset = 0;
        for part in parts {
            memory[offset..offset + part.len()].copy_from_slice(part);
            offset += part.len();
        }
        device.transfers.add(Transfer {
            direction: TransferDirection::ToCard,
            reason,
            bytes: size as u64,
        });
        Ok(Self::whole(inner))
    }

    /// Буфер в видеопамяти: процессор его не видит.
    pub(crate) fn storage(device: &Arc<Device>, purpose: Purpose, bytes: u64) -> Result<Self> {
        let location = MemoryLocation::GpuOnly;
        Inner::create(device, purpose, bytes, STORAGE, location, HostSide::None).map(Self::whole)
    }

    /// Буфер, в который видеокарта складывает данные для процессора.
    pub(crate) fn for_reading(device: &Arc<Device>, size: usize) -> Result<Self> {
        Inner::create(
            device,
            Purpose::Transfer,
            size as u64,
            vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuToCpu,
            HostSide::None,
        )
        .map(Self::whole)
    }

    /// Постоянный вход шейдера: процессор пишет его прямо на место.
    pub(crate) fn for_input(device: &Arc<Device>, purpose: Purpose, bytes: u64) -> Result<Self> {
        let host = HostSide::Writes(CardUses::default());
        let location = MemoryLocation::CpuToGpu;
        Inner::create(device, purpose, bytes, STORAGE, location, host).map(Self::whole)
    }

    /// Постоянный выход шейдера: процессор читает его прямо с места.
    pub(crate) fn for_output(device: &Arc<Device>, purpose: Purpose, bytes: u64) -> Result<Self> {
        let host = HostSide::Reads(CardUses::default());
        let location = MemoryLocation::GpuToCpu;
        Inner::create(device, purpose, bytes, STORAGE, location, host).map(Self::whole)
    }

    /// Место внутри буфера: `range` в байтах от его начала. Шейдер видит только эту часть, и длина списка в нём —
    /// её длина. Начало обязано быть кратно [`Gpu::part_step`](crate::Gpu::part_step).
    pub fn part(&self, range: Range<u64>) -> Result<Self> {
        let step = self.memory.device.part_step();
        let fits = range.start < range.end
            && range.end <= self.size
            && range.start.is_multiple_of(step)
            && range.end.is_multiple_of(WORD);
        if !fits {
            return Err(GpuError::failed(
                "место в буфере",
                format!("{range:?} не лежит в {} байтах с шагом {step}", self.size),
            ));
        }
        Ok(Self {
            memory: self.memory.clone(),
            offset: self.offset + range.start,
            size: range.end - range.start,
        })
    }

    pub(crate) fn bytes(&self) -> Result<&[u8]> {
        let memory = self
            .memory
            .allocation
            .as_ref()
            .and_then(Allocation::mapped_slice)
            .ok_or_else(unseen)?;
        let place = self.place();
        Ok(&memory[place.start as usize..place.end as usize])
    }

    /// Адрес участка памяти, открытой процессору.
    fn host_address(&self, offset: u64, bytes: usize) -> Result<NonNull<u8>> {
        let inside = offset
            .checked_add(bytes as u64)
            .is_some_and(|end| end <= self.size);
        if !inside {
            return Err(GpuError::failed("буфер", "обращение за край"));
        }
        let memory = self
            .memory
            .allocation
            .as_ref()
            .and_then(Allocation::mapped_ptr)
            .ok_or_else(unseen)?;
        // SAFETY: память отображена, пока жив буфер, а участок лежит внутри неё: это проверено выше.
        Ok(unsafe { memory.cast::<u8>().add((self.offset + offset) as usize) })
    }

    /// Кладёт байты прямо в память видеокарты. Вызывающий держит замок [`CardUses`] и проверил, что она этого
    /// участка не трогает.
    pub(crate) fn write_from_processor(&self, offset: u64, bytes: &[u8]) -> Result<()> {
        let memory = self.host_address(offset, bytes.len())?;
        // SAFETY: участок целиком внутри памяти; ни видеокарта, ни другой поток с ним сейчас не работают.
        unsafe { memory.copy_from_nonoverlapping(NonNull::from(bytes).cast(), bytes.len()) };
        Ok(())
    }

    /// Забирает байты прямо из памяти видеокарты. Условия те же, что у записи.
    pub(crate) fn read_by_processor(&self, offset: u64, bytes: &mut [u8]) -> Result<()> {
        let memory = self.host_address(offset, bytes.len())?;
        // SAFETY: то же.
        unsafe { memory.copy_to_nonoverlapping(NonNull::from(&mut *bytes).cast(), bytes.len()) };
        Ok(())
    }

    /// Размер в байтах.
    pub fn size(&self) -> u64 {
        self.size
    }

    pub(crate) fn raw(&self) -> vk::Buffer {
        self.memory.raw
    }

    /// Начало этого места в памяти.
    pub(crate) fn offset(&self) -> u64 {
        self.offset
    }

    /// Какие байты памяти занимает это место.
    pub(crate) fn place(&self) -> Range<u64> {
        self.offset..self.offset + self.size
    }

    /// Есть ли у этих мест общие байты.
    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let (own, other_place) = (self.place(), other.place());
        self.raw() == other.raw() && own.start < other_place.end && other_place.start < own.end
    }

    pub(crate) fn purpose(&self) -> Purpose {
        self.memory.purpose
    }

    /// `None`: процессор с этой памятью больше не работает.
    pub(crate) fn card_uses(&self) -> Option<&CardUses> {
        match &self.memory.host {
            HostSide::None => None,
            HostSide::Writes(uses) | HostSide::Reads(uses) => Some(uses),
        }
    }

    /// Ждёт ли процессор того, что напишет сюда шейдер.
    pub(crate) fn is_read_by_processor(&self) -> bool {
        matches!(self.memory.host, HostSide::Reads(_))
    }
}

/// Vulkan меряет буферы целыми четвёрками байтов.
const WORD: u64 = 4;

fn unseen() -> GpuError {
    GpuError::failed("буфер", "память недоступна процессору")
}

impl Inner {
    fn create(
        device: &Arc<Device>,
        purpose: Purpose,
        bytes: u64,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
        host: HostSide,
    ) -> Result<Self> {
        // Нулевой размер Vulkan запрещает, а пустой интерфейс — обычное дело.
        let size = bytes.max(WORD).next_multiple_of(WORD);
        let families = device.queues.families();
        let mut info = vk::BufferCreateInfo::default().size(size).usage(usage);
        if families.len() > 1 {
            // Буфером пользуются разные полосы, а таблицей процессора — и кадр, и фоновая работа сразу: без общего
            // доступа содержимое в чужом семействе очередей не определено.
            info = info
                .sharing_mode(vk::SharingMode::CONCURRENT)
                .queue_family_indices(&families);
        }
        // SAFETY: устройство живо; буфер освобождает `Drop`.
        let raw = unsafe { device.raw.create_buffer(&info, None) }
            .stage("создание буфера")
            .inspect_err(|error| device.note_shortage(error, purpose, size))?;
        let mut inner = Self {
            raw,
            allocation: None,
            size,
            purpose,
            host,
            device: device.clone(),
        };
        // SAFETY: буфер только что создан этим устройством.
        let requirements = unsafe { device.raw.get_buffer_memory_requirements(raw) };
        let allocation = device.allocate(purpose, requirements, location, Resource::Buffer)?;
        // SAFETY: память подобрана по требованиям этого буфера и больше никому не отдана.
        unsafe {
            device
                .raw
                .bind_buffer_memory(raw, allocation.memory(), allocation.offset())
        }
        .stage("память буфера")?;
        inner.allocation = Some(allocation);
        Ok(inner)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: запись команд держит копию `Buffer`, пока видеокарта не закончит,
        // поэтому последний владелец уходит уже после неё.
        unsafe { self.device.raw.destroy_buffer(self.raw, None) };
        if let Some(allocation) = self.allocation.take() {
            self.device.free(self.purpose, allocation);
        }
    }
}
