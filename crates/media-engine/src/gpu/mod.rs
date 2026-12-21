//! Видеокарта движка: общее с интерфейсом устройство wgpu.
//!
//! Движок не создаёт своего устройства. Поэтому собранный кадр — обычная текстура
//! интерфейса, и копировать её для показа не нужно.
pub(crate) mod dma_buf;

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
}

impl GpuContext {
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self { device, queue }
    }
}
