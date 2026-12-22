//! Видеокарта движка: общее с интерфейсом устройство wgpu.
//!
//! В редакторе движок не создаёт своего устройства. Поэтому собранный кадр — обычная текстура
//! интерфейса, и копировать её для показа не нужно. Своё устройство нужно только процессу
//! без окна: экспорту и проверкам.
pub(crate) mod dma_buf;
mod gate;

pub use gate::QuietGpu;

use crate::error::{EngineError, Result};

/// Возможности видеокарты, без которых кадры нельзя держать в видеопамяти.
/// Приложение запрашивает их при открытии устройства.
pub fn required_features() -> wgpu::Features {
    // Импорт кадров декодера и 16-битные плоскости для 10-битного видео.
    wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF | wgpu::Features::TEXTURE_FORMAT_16BIT_NORM
}

/// Устройство и очередь интерфейса. Копия дешёвая: внутри счётчики ссылок.
#[derive(Clone, Debug)]
pub struct GpuContext {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    gate: gate::SubmissionGate,
}

impl GpuContext {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            gate: gate::SubmissionGate::default(),
        }
    }

    /// Отправляет команды на видеокарту. Движок отправляет работу только так, а не через
    /// `queue`: иначе окно не сможет безопасно сменить размер.
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        let _pass = self.gate.pass();
        self.queue.submit([commands]);
    }

    /// Останавливает новые отправки движка на время настройки окна.
    pub fn quiet(&self) -> QuietGpu<'_> {
        self.gate.close()
    }

    /// Открывает видеокарту без окна.
    pub fn headless() -> Result<Self> {
        pollster::block_on(async {
            let gpu_error = |reason: String| EngineError::Gpu(reason);
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::VULKAN,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    // Как у окна редактора: обе программы должны выбрать одну видеокарту.
                    power_preference: wgpu::PowerPreference::LowPower,
                    ..Default::default()
                })
                .await
                .map_err(|error| gpu_error(error.to_string()))?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("fasticut headless device"),
                    required_features: required_features(),
                    // Кадр экспорта может быть больше экрана.
                    required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
                    ..Default::default()
                })
                .await
                .map_err(|error| gpu_error(error.to_string()))?;
            Ok(Self::new(device, queue))
        })
    }
}
