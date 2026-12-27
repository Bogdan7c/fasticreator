//! Текстура: картинка в видеопамяти.
use crate::{
    device::{Device, Resource},
    error::{Result, Stage},
    memory::Purpose,
};
use ash::vk;
use gpu_allocator::{MemoryLocation, vulkan::Allocation};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Устройство пикселя.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Яркость 8 бит.
    R8,
    /// Цветность 8 бит.
    Rg8,
    /// Яркость 10-битного видео.
    R16,
    /// Цветность 10-битного видео.
    Rg16,
    Rgba8,
    /// Тот же порядок, что у большинства окон.
    Bgra8,
    Rgba16,
    /// Одно число на точку: маска. Точности хватает на широкий мягкий край без ступенек.
    R16Float,
    /// Рабочий холст: хватает точности и допускает значения вне 0..1.
    Rgba16Float,
    /// Сумма многих картинок: у рабочего холста округления заметно копятся. Читать только по точкам,
    /// плавного перехода между ними видеокарта не обещает.
    Rgba32Float,
}

impl Format {
    pub(crate) const fn vulkan(self) -> vk::Format {
        match self {
            Self::R8 => vk::Format::R8_UNORM,
            Self::Rg8 => vk::Format::R8G8_UNORM,
            Self::R16 => vk::Format::R16_UNORM,
            Self::Rg16 => vk::Format::R16G16_UNORM,
            Self::Rgba8 => vk::Format::R8G8B8A8_UNORM,
            Self::Bgra8 => vk::Format::B8G8R8A8_UNORM,
            Self::Rgba16 => vk::Format::R16G16B16A16_UNORM,
            Self::R16Float => vk::Format::R16_SFLOAT,
            Self::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
            Self::Rgba32Float => vk::Format::R32G32B32A32_SFLOAT,
        }
    }

    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::R8 => 1,
            Self::Rg8 | Self::R16 | Self::R16Float => 2,
            Self::Rg16 | Self::Rgba8 | Self::Bgra8 => 4,
            Self::Rgba16 | Self::Rgba16Float => 8,
            Self::Rgba32Float => 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub(crate) const fn extent(self) -> vk::Extent2D {
        vk::Extent2D {
            width: self.width,
            height: self.height,
        }
    }
}

/// Прямоугольник внутри текстуры, в пикселях.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    Nearest,
    Linear,
}

/// Что видно за краем текстуры.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wrap {
    /// Продолжается крайний пиксель.
    Clamp,
    Repeat,
    Mirror,
}

/// Способ чтения текстуры шейдером.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Sampler {
    pub magnify: Filter,
    pub minify: Filter,
    pub wrap: Wrap,
}

impl Sampler {
    pub const LINEAR: Self = Self {
        magnify: Filter::Linear,
        minify: Filter::Linear,
        wrap: Wrap::Clamp,
    };

    pub(crate) fn create(self, device: &ash::Device) -> Result<vk::Sampler> {
        let filter = |filter| match filter {
            Filter::Nearest => vk::Filter::NEAREST,
            Filter::Linear => vk::Filter::LINEAR,
        };
        let wrap = match self.wrap {
            Wrap::Clamp => vk::SamplerAddressMode::CLAMP_TO_EDGE,
            Wrap::Repeat => vk::SamplerAddressMode::REPEAT,
            Wrap::Mirror => vk::SamplerAddressMode::MIRRORED_REPEAT,
        };
        let info = vk::SamplerCreateInfo::default()
            .mag_filter(filter(self.magnify))
            .min_filter(filter(self.minify))
            .address_mode_u(wrap)
            .address_mode_v(wrap)
            .address_mode_w(wrap);
        // SAFETY: устройство живо; выборщиком владеет `Gpu` и освобождает его сам.
        unsafe { device.create_sampler(&info, None) }.stage("способ чтения текстуры")
    }
}

/// Откуда взялась память текстуры: от этого зависят первый и последний барьеры.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Наша память. Содержимое новой текстуры неопределённо.
    Own,
    /// Поверхность декодера или кодера, видимая через DMA-BUF.
    Shared,
    /// Картинка окна: память принадлежит системе показа.
    Window,
}

/// Кто освобождает память изображения.
pub(crate) enum Memory {
    Pool(Purpose, Allocation),
    /// Чужая память, принятая отдельным куском.
    Imported(vk::DeviceMemory),
    /// Ничего нашего: и память, и само изображение вернёт окно.
    Window,
}

/// Копия дешёвая: картинка остаётся одной. Память освобождается с последней копией, а запись
/// команд держит свою до тех пор, пока видеокарта не закончит.
#[derive(Clone)]
pub struct Texture(Arc<Inner>);

struct Inner {
    image: vk::Image,
    view: vk::ImageView,
    memory: Option<Memory>,
    size: Size,
    format: Format,
    origin: Origin,
    /// Есть ли в текстуре содержимое, которое нельзя терять.
    filled: AtomicBool,
    device: Arc<Device>,
}

impl Texture {
    pub(crate) fn create(
        device: &Arc<Device>,
        purpose: Purpose,
        size: Size,
        format: Format,
    ) -> Result<Self> {
        // Пустой холст не имеет смысла для Vulkan; одна точка ничего не испортит.
        let size = Size::new(size.width.max(1), size.height.max(1));
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format.vulkan())
            .extent(size.extent().into())
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(
                vk::ImageUsageFlags::COLOR_ATTACHMENT
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_SRC
                    | vk::ImageUsageFlags::TRANSFER_DST,
            );
        // SAFETY: устройство живо; при любой ошибке ниже изображение удаляется.
        let image = unsafe { device.raw.create_image(&info, None) }
            .stage("создание текстуры")
            .inspect_err(|error| {
                let row = u64::from(size.width) * format.bytes_per_pixel() as u64;
                device.note_shortage(error, purpose, row * u64::from(size.height));
            })?;
        let destroy = |error| {
            // SAFETY: изображение ещё никому не отдано.
            unsafe { device.raw.destroy_image(image, None) };
            error
        };
        // SAFETY: изображение создано этим устройством.
        let requirements = unsafe { device.raw.get_image_memory_requirements(image) };
        let allocation = device
            .allocate(
                purpose,
                requirements,
                MemoryLocation::GpuOnly,
                Resource::Image,
            )
            .map_err(destroy)?;
        // SAFETY: память подобрана по требованиям изображения и принадлежит только ему.
        let bound = unsafe {
            device
                .raw
                .bind_image_memory(image, allocation.memory(), allocation.offset())
        }
        .stage("память текстуры");
        if let Err(error) = bound {
            device.free(purpose, allocation);
            return Err(destroy(error));
        }
        Self::adopt(
            device,
            image,
            Memory::Pool(purpose, allocation),
            size,
            format,
            Origin::Own,
        )
    }

    /// Берёт готовое изображение под свою ответственность, даже если вид создать не удалось.
    pub(crate) fn adopt(
        device: &Arc<Device>,
        image: vk::Image,
        memory: Memory,
        size: Size,
        format: Format,
        origin: Origin,
    ) -> Result<Self> {
        let mut inner = Inner {
            image,
            view: vk::ImageView::null(),
            memory: Some(memory),
            size,
            format,
            origin,
            filled: AtomicBool::new(false),
            device: device.clone(),
        };
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format.vulkan())
            .subresource_range(WHOLE);
        // SAFETY: изображение живо и имеет память; вид освобождает `Drop`.
        inner.view = unsafe { device.raw.create_image_view(&info, None) }.stage("вид текстуры")?;
        Ok(Self(Arc::new(inner)))
    }

    pub fn size(&self) -> Size {
        self.0.size
    }

    pub fn width(&self) -> u32 {
        self.0.size.width
    }

    pub fn height(&self) -> u32 {
        self.0.size.height
    }

    pub fn format(&self) -> Format {
        self.0.format
    }

    /// Для чего память под картинкой. Поверхности кодеков и окна выделил не Vulkan.
    pub(crate) fn purpose(&self) -> Purpose {
        match &self.0.memory {
            Some(Memory::Pool(purpose, _)) => *purpose,
            Some(Memory::Imported(_)) => Purpose::Decoder,
            Some(Memory::Window) | None => Purpose::Interface,
        }
    }

    pub(crate) fn image(&self) -> vk::Image {
        self.0.image
    }

    pub(crate) fn view(&self) -> vk::ImageView {
        self.0.view
    }

    pub(crate) fn origin(&self) -> Origin {
        self.0.origin
    }

    pub(crate) fn is_filled(&self) -> bool {
        self.0.filled.load(Ordering::Acquire)
    }

    pub(crate) fn set_filled(&self, filled: bool) {
        self.0.filled.store(filled, Ordering::Release);
    }
}

/// Одна и та же картинка в видеопамяти, а не одинаковые пиксели.
impl PartialEq for Texture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Texture {}

impl std::fmt::Debug for Texture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Texture")
            .field("size", &self.0.size)
            .field("format", &self.0.format)
            .finish_non_exhaustive()
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: запись команд держит копию текстуры, пока видеокарта не закончит, поэтому
        // последний владелец уходит уже после неё. Пустой вид Vulkan разрешает удалять.
        unsafe {
            self.device.raw.destroy_image_view(self.view, None);
            match self.memory.take() {
                Some(Memory::Pool(purpose, allocation)) => {
                    self.device.raw.destroy_image(self.image, None);
                    self.device.free(purpose, allocation);
                }
                Some(Memory::Imported(memory)) => {
                    self.device.raw.destroy_image(self.image, None);
                    self.device.raw.free_memory(memory, None);
                }
                Some(Memory::Window) | None => {}
            }
        }
    }
}

/// Вся текстура целиком: слоёв и уменьшенных копий у нас не бывает.
pub(crate) const WHOLE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};
