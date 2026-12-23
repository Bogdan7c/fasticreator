//! Показ готовых картинок: превращает ответ движка в текстуру интерфейса.
//!
//! Контракт медиасервиса, модель и состояние не знают про `egui`: перевод живёт здесь.
use crate::{
    engine::playback::DeviceFrame,
    gpu_textures::{GpuTextures, NativeTexture},
    media::FramePicture,
    model::time::Time,
};
use media_engine::{playback::ViewTag, render::LayerIssue};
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
    /// Порядковый номер: по нему видно, что кадр сменился.
    number: u64,
    at: Time,
    picture: Picture,
    /// Кадр для цветовых приборов. Нет только у пикселей проверок.
    source: Option<gpu::Texture>,
    /// Другие виды этого же кадра.
    views: Vec<(ViewTag, gpu::Texture)>,
    issues: Vec<LayerIssue>,
}

impl PresentedFrame {
    /// Момент монтажа, который изображает кадр.
    pub(crate) const fn at(&self) -> Time {
        self.at
    }

    pub(crate) fn texture(&self) -> egui::load::SizedTexture {
        self.picture.texture()
    }

    pub(crate) const fn number(&self) -> u64 {
        self.number
    }

    pub(crate) const fn source(&self) -> Option<&gpu::Texture> {
        self.source.as_ref()
    }

    /// `None` — такой вид не заказан или рисуется только на паузе.
    pub(crate) fn view(&self, tag: ViewTag) -> Option<&gpu::Texture> {
        let mut views = self.views.iter();
        views.find(|(known, _)| *known == tag).map(|(_, view)| view)
    }

    /// Слои, которые не удалось нарисовать.
    pub(crate) fn issues(&self) -> &[LayerIssue] {
        &self.issues
    }
}

/// Владелец кадра превью.
#[derive(Default)]
pub(crate) struct FramePresentation {
    loader: PictureLoader,
    current: Option<PresentedFrame>,
    /// Сколько кадров показано.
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
        let source = match &frame.picture {
            FramePicture::Gpu(texture) => Some(texture.clone()),
            #[cfg(test)]
            FramePicture::Pixels(_) => None,
        };
        self.shown += 1;
        self.current = Some(PresentedFrame {
            number: self.shown,
            at: crate::engine::to_project_time(frame.at),
            picture,
            source,
            views: frame.views,
            issues: frame.issues,
        });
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
