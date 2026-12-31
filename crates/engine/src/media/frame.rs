//! Картинка, которую исполнитель отдаёт интерфейсу.
use media_engine::timeline::PixelSize;

/// Готовая картинка. Движок отдаёт только текстуры: пиксели через процессор не проходят.
#[derive(Debug, Clone, PartialEq)]
pub enum FramePicture {
    /// Текстура на той же видеокарте, что рисует интерфейс.
    Gpu(gpu::Texture),
    /// Пиксели управляемого исполнителя: им пользуются проверки без видеокарты.
    #[cfg(any(test, feature = "test-support"))]
    Pixels(FrameImage),
}

impl FramePicture {
    /// Текстура кадра. `None` — только у пикселей, которыми пользуются проверки без видеокарты.
    pub const fn texture(&self) -> Option<&gpu::Texture> {
        match self {
            Self::Gpu(texture) => Some(texture),
            #[cfg(any(test, feature = "test-support"))]
            Self::Pixels(_) => None,
        }
    }

    pub fn size(&self) -> PixelSize {
        let (width, height) = match self {
            Self::Gpu(texture) => (texture.width(), texture.height()),
            #[cfg(any(test, feature = "test-support"))]
            Self::Pixels(image) => (image.width, image.height),
        };
        PixelSize { width, height }
    }

    /// Пиксели управляемого исполнителя.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn pixels(&self) -> Option<&FrameImage> {
        match self {
            Self::Gpu(_) => None,
            Self::Pixels(image) => Some(image),
        }
    }
}

/// Пиксели RGBA8 с проверенным размером.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[cfg(any(test, feature = "test-support"))]
impl FrameImage {
    /// `None`, если число байтов не совпадает с размером.
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(u64::from(width) * u64::from(height) * 4).ok()?;
        (pixels.len() == expected).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}
