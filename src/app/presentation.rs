//! Показ готовых картинок: превращает ответ движка в текстуру интерфейса.
//!
//! Контракт медиасервиса, модель и состояние не знают про `egui`: перевод живёт здесь.
use crate::{
    engine::playback::DeviceFrame,
    gpu_textures::{GpuTextures, NativeTexture},
    media::FramePicture,
    model::time::Time,
};
use media_engine::render::LayerIssue;
use std::sync::Arc;

/// Картинка, готовая к рисованию в панели.
pub(crate) enum Picture {
    /// Кадр остаётся в видеопамяти, панель рисует его напрямую.
    Native(NativeTexture),
    /// Пиксели управляемого исполнителя из проверок.
    #[cfg(test)]
    Uploaded(egui::TextureHandle),
}

impl Picture {
    pub(crate) fn texture(&self) -> egui::load::SizedTexture {
        match self {
            Self::Native(texture) => texture.sized(),
            #[cfg(test)]
            Self::Uploaded(texture) => egui::load::SizedTexture::from_handle(texture),
        }
    }
}

/// Создаёт текстуры интерфейса из ответов движка.
#[derive(Clone, Default)]
pub(crate) struct PictureLoader {
    /// Нет только в проверках без видеокарты.
    textures: Option<Arc<GpuTextures>>,
}

impl PictureLoader {
    pub(crate) fn new(textures: Arc<GpuTextures>) -> Self {
        Self {
            textures: Some(textures),
        }
    }

    /// `None` означает кадр видеокарты без самой видеокарты: показать его негде.
    pub(crate) fn load(
        &self,
        #[cfg_attr(
            not(test),
            expect(unused_variables, reason = "нужен пикселям проверок")
        )]
        context: &egui::Context,
        picture: &FramePicture,
    ) -> Option<Picture> {
        match picture {
            FramePicture::Gpu(texture) => self
                .textures
                .as_ref()
                .map(|textures| Picture::Native(textures.register(texture))),
            #[cfg(test)]
            FramePicture::Pixels(image) => {
                let pixels = egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.pixels(),
                );
                Some(Picture::Uploaded(context.load_texture(
                    "test-picture",
                    pixels,
                    egui::TextureOptions::LINEAR,
                )))
            }
        }
    }
}

/// Кадр, который сейчас виден в превью.
pub(crate) struct PresentedFrame {
    at: Time,
    picture: Picture,
    issues: Vec<LayerIssue>,
    software_decoded: bool,
}

impl PresentedFrame {
    /// Момент монтажа, который изображает кадр.
    pub(crate) const fn at(&self) -> Time {
        self.at
    }

    pub(crate) fn texture(&self) -> egui::load::SizedTexture {
        self.picture.texture()
    }

    /// Слои, которые не удалось нарисовать.
    pub(crate) fn issues(&self) -> &[LayerIssue] {
        &self.issues
    }

    /// Часть кадра декодировал процессор: видеокарта не знает этот формат.
    pub(crate) const fn software_decoded(&self) -> bool {
        self.software_decoded
    }
}

/// Владелец кадра превью.
#[derive(Default)]
pub(crate) struct FramePresentation {
    loader: PictureLoader,
    current: Option<PresentedFrame>,
    /// Сколько кадров показано: по числу видно, что путь кадра действительно пройден.
    #[cfg(test)]
    shown: u64,
}

impl FramePresentation {
    pub(crate) fn new(loader: PictureLoader) -> Self {
        Self {
            loader,
            ..Self::default()
        }
    }

    pub(crate) fn present(&mut self, context: &egui::Context, frame: DeviceFrame) {
        let Some(picture) = self.loader.load(context, &frame.picture) else {
            return;
        };
        self.current = Some(PresentedFrame {
            at: crate::engine::to_project_time(frame.at),
            picture,
            issues: frame.issues,
            software_decoded: !frame.software_decoded.is_empty(),
        });
        #[cfg(test)]
        {
            self.shown += 1;
        }
    }

    pub(crate) const fn current(&self) -> Option<&PresentedFrame> {
        self.current.as_ref()
    }

    /// Смена проекта не должна оставлять чужое изображение.
    pub(crate) fn clear(&mut self) {
        self.current = None;
    }

    #[cfg(test)]
    pub(crate) const fn shown_frames(&self) -> u64 {
        self.shown
    }
}
