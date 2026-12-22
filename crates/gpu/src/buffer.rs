//! Буфер, который пишет процессор, а читает видеокарта (или наоборот, в проверках).
use crate::{
    device::{Device, Resource},
    error::{GpuError, Result, Stage},
    memory::Purpose,
};
use ash::vk;
use gpu_allocator::{MemoryLocation, vulkan::Allocation};
use std::sync::Arc;

/// Копия дешёвая: память одна на всех.
#[derive(Clone)]
pub struct Buffer(Arc<Inner>);

struct Inner {
    raw: vk::Buffer,
    /// `None` только внутри `Drop`.
    allocation: Option<Allocation>,
    device: Arc<Device>,
}

impl Buffer {
    /// Буфер с готовым содержимым: вершины, индексы, параметры или пиксели.
    /// `parts` складываются подряд.
    pub(crate) fn filled(device: &Arc<Device>, parts: &[&[u8]]) -> Result<Self> {
        let size = parts.iter().map(|part| part.len()).sum::<usize>();
        let usage = vk::BufferUsageFlags::TRANSFER_SRC
            | vk::BufferUsageFlags::VERTEX_BUFFER
            | vk::BufferUsageFlags::INDEX_BUFFER
            | vk::BufferUsageFlags::STORAGE_BUFFER;
        let mut inner = Inner::create(device, size, usage, MemoryLocation::CpuToGpu)?;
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
        Ok(Self(Arc::new(inner)))
    }

    /// Буфер, в который видеокарта складывает пиксели для процессора.
    #[cfg(feature = "readback")]
    pub(crate) fn for_reading(device: &Arc<Device>, size: usize) -> Result<Self> {
        let usage = vk::BufferUsageFlags::TRANSFER_DST;
        Inner::create(device, size, usage, MemoryLocation::GpuToCpu)
            .map(|inner| Self(Arc::new(inner)))
    }

    #[cfg(feature = "readback")]
    pub(crate) fn bytes(&self) -> Result<&[u8]> {
        self.0
            .allocation
            .as_ref()
            .and_then(Allocation::mapped_slice)
            .ok_or_else(|| GpuError::failed("буфер", "память недоступна процессору"))
    }

    pub(crate) fn raw(&self) -> vk::Buffer {
        self.0.raw
    }
}

impl Inner {
    fn create(
        device: &Arc<Device>,
        size: usize,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
    ) -> Result<Self> {
        let info = vk::BufferCreateInfo::default()
            // Нулевой размер Vulkan запрещает, а пустой интерфейс — обычное дело.
            .size(size.max(4) as u64)
            .usage(usage);
        // SAFETY: устройство живо; буфер освобождает `Drop`.
        let raw = unsafe { device.raw.create_buffer(&info, None) }.stage("создание буфера")?;
        let mut inner = Self {
            raw,
            allocation: None,
            device: device.clone(),
        };
        // SAFETY: буфер только что создан этим устройством.
        let requirements = unsafe { device.raw.get_buffer_memory_requirements(raw) };
        let allocation =
            device.allocate(Purpose::Transfer, requirements, location, Resource::Buffer)?;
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
            self.device.free(Purpose::Transfer, allocation);
        }
    }
}
