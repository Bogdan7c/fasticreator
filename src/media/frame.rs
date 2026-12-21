//! Картинка, которую исполнитель отдаёт интерфейсу.

/// Готовая картинка. Движок отдаёт только текстуры: пиксели через процессор не проходят.
#[derive(Debug, Clone, PartialEq)]
pub enum FramePicture {
    /// Текстура на той же видеокарте, что рисует интерфейс.
    Gpu(wgpu::Texture),
    /// Пиксели управляемого исполнителя: им пользуются проверки без видеокарты.
    #[cfg(test)]
    Pixels(FrameImage),
}

/// Пиксели RGBA8 с проверенным размером.
#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[cfg(test)]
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
